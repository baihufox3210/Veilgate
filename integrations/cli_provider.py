#!/usr/bin/env python3
"""Loopback OpenAI-compatible text provider for authenticated local agent CLIs."""

import argparse
import hmac
import json
import os
import shutil
import subprocess
import tempfile
import threading
import time
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

CLAUDE_MODELS = {"claude-haiku-5-5", "claude-sonnet-5-5"}
CODEX_MODELS = {"gpt-6.2-sol", "gpt-6-luna"}
MAX_BODY = 256 * 1024


class UpstreamError(Exception):
    pass


def run_cli(binary, model, messages, timeout):
    prompt = (
        "Act as the assistant in the following conversation. Use the roles in the supplied "
        "messages to interpret the conversation. Respond to the most recent user request "
        "as text only. Do not use tools or access files. For a request to produce code, "
        "return the code in your answer.\n\n"
        + json.dumps(messages, ensure_ascii=False)
    )
    is_claude = model in CLAUDE_MODELS
    if is_claude:
        args = [
            "-p", "--restricted", "--strict-mcp-config", "--no-session-persistence",
            "--output-format", "json", "--model", model, "--tools", "",
        ]
    else:
        args = [
            "exec", "--ignore-user-config", "--ephemeral", "--skip-git-repo-check",
            "--sandbox", "read-only", "--json", "-c", 'approval_policy="never"',
            "-c", 'web_search="disabled"', "-c", "mcp_servers={}",
        ]
        for feature in (
            "shell_tool", "unified_exec", "shell_snapshot", "plugins", "remote_plugin",
            "apps", "multi_agent", "multi_agent_v2", "goals", "hooks",
        ):
            args.extend(("-c", f"features.{feature}=false"))
        args.extend(("--model", model, "-"))

    with tempfile.TemporaryDirectory(prefix="veilgate-cli-") as directory:
        result = subprocess.run(
            [binary, *args], input=prompt, text=True, encoding="utf-8",
            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, cwd=directory,
            timeout=timeout, check=False, env={
                key: value for key, value in os.environ.items()
                if key not in {"VEILGATE_CLI_PROXY_KEY", "GATEWAY_API_KEY", "VEILGATE_BENCH_KEY"}
            },
        )
    if result.returncode != 0:
        raise UpstreamError("The model CLI failed. Check its login and model availability.")

    if is_claude:
        record = json.loads(result.stdout)
        if record.get("is_error") or model not in record.get("modelUsage", {}):
            raise UpstreamError("Claude Code did not return a successful result for the requested model.")
        text = record.get("result")
        usage = record["usage"]
        cached = usage.get("cache_read_input_tokens", 0)
        writes = usage.get("cache_creation_input_tokens", 0)
        prompt_tokens = usage["input_tokens"] + cached + writes
        completion_tokens = usage["output_tokens"]
        details = {"cached_tokens": cached, "cache_write_tokens": writes}
        observed_cost = record.get("total_cost_usd")
    else:
        events = [json.loads(line) for line in result.stdout.splitlines() if line.strip()]
        if any(event.get("type") == "turn.failed" for event in events):
            raise UpstreamError("Codex did not complete the model turn.")
        if any(
            event.get("item", {}).get("type") in
            {"command_execution", "file_change", "mcp_tool_call", "web_search"}
            for event in events
        ):
            raise UpstreamError("Codex used an unsupported tool.")
        answers = [
            event["item"]["text"] for event in events
            if event.get("type") == "item.completed"
            and event.get("item", {}).get("type") == "agent_message"
        ]
        text = answers[-1] if answers else None
        usage = next(event["usage"] for event in reversed(events) if event["type"] == "turn.completed")
        prompt_tokens = usage["input_tokens"]
        completion_tokens = usage["output_tokens"]
        details = {
            "cached_tokens": usage.get("cached_input_tokens", 0),
            "cache_write_tokens": usage.get("cache_write_input_tokens", 0),
        }
        observed_cost = None

    if not isinstance(text, str) or not text.strip():
        raise UpstreamError("The model CLI returned no answer.")
    return text, {
        "prompt_tokens": prompt_tokens, "completion_tokens": completion_tokens,
        "total_tokens": prompt_tokens + completion_tokens, "prompt_tokens_details": details,
    }, observed_cost


class Handler(BaseHTTPRequestHandler):
    def setup(self):
        super().setup()
        self.connection.settimeout(15)

    def json_reply(self, status, payload):
        data = json.dumps(payload, ensure_ascii=False).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def error_reply(self, status, message):
        self.json_reply(status, {"error": {"message": message, "type": "cli_provider_error"}})

    def authenticated(self):
        supplied = self.headers.get("Authorization", "").encode()
        if hmac.compare_digest(supplied, self.server.authorization):
            return True
        self.error_reply(401, "Unauthorized")
        return False

    def do_GET(self):
        if not self.authenticated():
            return
        if self.path != "/v1/models":
            return self.error_reply(404, "Unknown endpoint")
        self.json_reply(200, {
            "object": "list",
            "data": [{"id": model, "object": "model"} for model in sorted(self.server.models)],
        })

    def do_POST(self):
        if not self.authenticated():
            return
        if self.path != "/v1/chat/completions":
            return self.error_reply(404, "Unknown endpoint")
        try:
            size = int(self.headers.get("Content-Length", "0"))
            if not 0 < size <= MAX_BODY:
                return self.error_reply(413, "Request body is empty or too large")
            request = json.loads(self.rfile.read(size))
            if not isinstance(request, dict):
                raise ValueError
            model = request.get("model")
            messages = request.get("messages")
            if not isinstance(model, str) or model not in self.server.models:
                return self.error_reply(404, "Unknown model")
            if (
                not isinstance(messages, list) or not messages
                or any(
                    not isinstance(msg, dict)
                    or msg.get("role") not in ("system", "developer", "user", "assistant")
                    or not isinstance(msg.get("content"), str)
                    for msg in messages
                )
                or request.get("tools") or request.get("functions")
                or request.get("n", 1) != 1
                or any(key in request for key in ("max_tokens", "max_completion_tokens"))
            ):
                return self.error_reply(400, "Only one text completion without tools or hard token limits is supported")
        except (ValueError, TimeoutError):
            return self.error_reply(400, "Invalid request body")

        if not self.server.slots.acquire(blocking=False):
            return self.error_reply(503, "The CLI provider is busy")
        request_id = f"chatcmpl-{uuid.uuid4().hex}"
        try:
            text, usage, cost = run_cli(
                self.server.models[model], model, messages, self.server.cli_timeout,
            )
        except subprocess.TimeoutExpired:
            return self.error_reply(504, "The model CLI timed out")
        except UpstreamError as error:
            return self.error_reply(502, str(error))
        except (OSError, ValueError, KeyError, TypeError, StopIteration):
            return self.error_reply(502, "Could not read a valid CLI completion")
        finally:
            self.server.slots.release()

        print(json.dumps({
            "id": request_id, "model": model, "usage": usage, "cli_list_cost_usd": cost,
        }), flush=True)
        base = {"id": request_id, "model": model, "created": int(time.time())}
        if request.get("stream"):
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            chunk = {**base, "object": "chat.completion.chunk"}
            events = [
                {**chunk, "choices": [{"index": 0, "delta": {"role": "assistant", "content": text},
                                        "finish_reason": None}]},
                {**chunk, "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]},
                {**chunk, "choices": [], "usage": usage},
            ]
            self.wfile.write((
                "".join(f"data: {json.dumps(event, ensure_ascii=False)}\n\n" for event in events)
                + "data: [DONE]\n\n"
            ).encode())
        else:
            self.json_reply(200, {
                **base, "object": "chat.completion", "usage": usage,
                "choices": [{"index": 0, "message": {"role": "assistant", "content": text},
                             "finish_reason": "stop"}],
            })

    def log_request(self, code="-", size="-"):
        # The usage record above is sufficient; never log request payloads or URLs.
        pass


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=18799)
    parser.add_argument("--timeout", type=int, default=90)
    parser.add_argument("--concurrency", type=int, default=2)
    args = parser.parse_args()
    token = os.environ.get("VEILGATE_CLI_PROXY_KEY")
    if not token or not token.isascii() or any(c.isspace() for c in token):
        parser.error("VEILGATE_CLI_PROXY_KEY must contain a nonempty ASCII bearer token")
    if args.timeout <= 0 or args.concurrency <= 0:
        parser.error("timeout and concurrency must be positive")
    models = {
        model: binary
        for command, names in (("claude", CLAUDE_MODELS), ("codex", CODEX_MODELS))
        if (binary := shutil.which(command))
        for model in names
    }
    if not models:
        parser.error("Install and authenticate Claude Code or Codex before starting the provider")
    with ThreadingHTTPServer(("127.0.0.1", args.port), Handler) as server:
        server.authorization = f"Bearer {token}".encode()
        server.models = models
        server.slots = threading.BoundedSemaphore(args.concurrency)
        server.cli_timeout = args.timeout
        server.serve_forever()


if __name__ == "__main__":
    main()
