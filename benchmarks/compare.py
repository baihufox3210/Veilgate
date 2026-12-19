#!/usr/bin/env python3
"""Run the same synthetic tickets through each gateway provider selection."""

import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import subprocess
import time
from urllib.error import HTTPError, URLError
from urllib.parse import urlencode
from urllib.request import Request, urlopen

MODES = ("local", "cloud", "auto")
FIXTURE = Path(__file__).with_name("support_tickets.json")
FIELDS = ("ticket", "issue", "state", "next_action")
PROMPT = (
    "Extract a support summary as one JSON object with string keys "
    "ticket, issue, state, next_action. Use the ticket's short phrases without "
    "inventing facts. Return only the JSON object.\n\n"
)
POLICY_ERRORS = {"PolicyViolation", "PrivacyRedaction"}


def http(base, path, body=None):
    headers = {}
    if key := os.environ.get("VEILGATE_BENCH_KEY"):
        headers["Authorization"] = f"Bearer {key}"
    if body is not None:
        headers["Content-Type"] = "application/json"
        body = json.dumps(body).encode()
    return urlopen(Request(base.rstrip("/") + path, data=body, headers=headers), timeout=120)


def quality(content, expected):
    try:
        value = json.loads(content)
    except (TypeError, ValueError):
        return 0
    if not isinstance(value, dict):
        return 0
    return sum(
        isinstance(value.get(field), str)
        and value[field].strip().casefold() == expected[field].casefold()
        for field in FIELDS
    )


def request_case(base, mode, case, repeat):
    row = {"mode": mode, "case": case["id"], "repeat": repeat, "outcome": "failed"}
    started = time.monotonic()
    try:
        with http(base, "/v1/veilgate/chat/stream", {
            "provider_selection": mode,
            "temperature": 0,
            "messages": [{"role": "user", "content": PROMPT + case["ticket"]}],
        }) as response:
            for line in response:
                event = json.loads(line)
                if event["type"] == "delta" and event.get("content") and "first_text_ms" not in row:
                    row["first_text_ms"] = (time.monotonic() - started) * 1000
                if event["type"] == "analysis_completed" and "classification" in event:
                    row["classification"] = event["classification"]
                    row["classification_ms"] = event["classification_ms"]
                if event["type"] == "routed":
                    row["initial_provider"] = event.get("provider")
                    row["candidate_assessments"] = event.get("candidate_assessments")
                if event["type"] == "generation_started":
                    row["configured_model"] = event.get("model")
                if event["type"] == "error":
                    row["error"] = event.get("code", "GatewayError")
                    if row["error"] in POLICY_ERRORS:
                        row["outcome"] = "policy_denied"
                    elif row["error"] == "UnsupportedModelCapability":
                        row["outcome"] = "capability_denied"
                    elif row["error"] == "ClarificationRequired":
                        row["outcome"] = "needs_clarification"
                    break
                if event["type"] != "result":
                    continue
                result = event["data"]
                routing = result["routing"]
                provider = result["provider"]
                outcome = "success"
                if mode != "auto" and provider != mode:
                    rule = routing.get("rule") or ""
                    outcome = "policy_redirected" if rule.startswith(("privacy.", "guard.")) else "route_mismatch"
                row.update(
                    outcome=outcome,
                    request_id=result["id"],
                    provider=provider,
                    provider_name=routing.get("provider_name"),
                    model=result["model"],
                    rule=routing.get("rule"),
                    legacy_task_type=routing.get("task_type"),
                    legacy_complexity=routing.get("complexity"),
                    fallback_from=routing.get("fallback_from"),
                    quality_fields=quality(result["content"], case["expected"]),
                    generation_usage=(result.get("usage") or {}).get("generation"),
                    gateway_first_text_ms=(result.get("performance") or {}).get("first_text_ms"),
                    gateway_generation_ms=(result.get("performance") or {}).get("generation_ms"),
                )
                break
            else:
                row["error"] = "MissingTerminalEvent"
    except HTTPError as error:
        row["error"] = f"HTTP {error.code}"
    except (URLError, TimeoutError, OSError, ValueError, KeyError) as error:
        row["error"] = type(error).__name__
    row["total_ms"] = (time.monotonic() - started) * 1000
    return row


def add_costs(base, rows):
    requests = {row["request_id"]: row for row in rows if "request_id" in row}
    before = None
    while requests:
        query = {"limit": 200}
        if before is not None:
            query["before"] = before
        with http(base, "/v1/veilgate/requests?" + urlencode(query)) as response:
            page = json.load(response)["data"]
        for item in page:
            if row := requests.pop(item["id"], None):
                row["cost_record"] = {
                    key: item.get(key) for key in (
                        "cost_usd", "price_source", "baseline_cost_usd",
                        "baseline_model", "baseline_source",
                    )
                }
        if len(page) < 200:
            break
        before = page[-1]["created_at"]


def percentile(rows, field, quantile):
    values = sorted(row[field] for row in rows if row.get(field) is not None)
    return values[math.ceil(len(values) * quantile) - 1] if values else None


def summarize(rows):
    # Require every mode to complete every measured repetition for paired comparisons.
    pairs = {
        (row["case"], row["repeat"], row["mode"])
        for row in rows if row["outcome"] == "success"
    }
    repeats = {row["repeat"] for row in rows}
    common = sorted({
        row["case"] for row in rows
        if all(
            (row["case"], repeat, mode) in pairs
            for repeat in repeats
            for mode in MODES
        )
    })
    groups = {}
    for mode in MODES:
        group = [row for row in rows if row["mode"] == mode]
        paired = [row for row in group if row["case"] in common]
        counts = {outcome: sum(row["outcome"] == outcome for row in group) for outcome in (
            "success", "policy_denied", "policy_redirected", "capability_denied", "needs_clarification", "route_mismatch", "failed",
        )}
        groups[mode] = {
            "requests": len(group),
            "outcomes": counts,
            "success_rate": counts["success"] / len(group),
            "policy_denied_rate": counts["policy_denied"] / len(group),
            "policy_redirected_rate": counts["policy_redirected"] / len(group),
            "answered_by": {side: sum(row.get("provider") == side for row in group) for side in MODES[:2]},
            "fallbacks": sum(bool(row.get("fallback_from")) for row in group),
            "paired_count": len(paired),
            "paired_quality_fields_fraction": (
                sum(row["quality_fields"] for row in paired) / (len(paired) * len(FIELDS))
                if paired else None
            ),
            "paired_latency_ms": {
                field: {
                    "count": sum(row.get(field) is not None for row in paired),
                    "p50": percentile(paired, field, .50),
                    "p95": percentile(paired, field, .95),
                } for field in ("first_text_ms", "total_ms")
            },
        }
    return {"paired_case_ids": common, "groups": groups}



def generation_cost(row):
    if row["provider"] == "local":
        return row.get("local_generation_assumption_usd")
    record = row.get("cost_record") or {}
    usage = row.get("generation_usage") or {}
    if (
        record.get("price_source") not in {None, "", "none", "unknown"}
        and (usage.get("prompt_tokens", 0) or usage.get("completion_tokens", 0))
    ):
        return record.get("cost_usd")
    return None


def replay_baselines(rows):
    """Compare successful, policy-allowed forced routes without new provider calls."""
    pairs = {}
    for row in rows:
        if row["mode"] in MODES[:2] and row["outcome"] == "success":
            pairs.setdefault((row["case"], row["repeat"]), {})[row["mode"]] = row

    selected = {"local_first": [], "lowest_estimated_generation_cost": [], "best_observed_quality": []}
    for options_by_mode in pairs.values():
        options = list(options_by_mode.values())
        quality = max(options, key=lambda row: (row["quality_fields"], row["provider"] == "local"))
        selected["best_observed_quality"].append(quality)
        selected["local_first"].append(options_by_mode.get("local", options[0]))
        costs = [generation_cost(row) for row in options]
        if all(cost is not None for cost in costs):
            index = min(range(len(options)), key=lambda index: (costs[index], options[index]["provider"] != "local"))
            selected["lowest_estimated_generation_cost"].append(options[index])

    return {
        name: {
            "covered_pairs": len(chosen),
            "quality_fields_fraction": (
                sum(row["quality_fields"] for row in chosen) / (len(chosen) * len(FIELDS))
                if chosen else None
            ),
            "cloud_calls": sum(row["provider"] == "cloud" for row in chosen),
        }
        for name, chosen in selected.items()
    }


def routing_quality(rows):
    """Check the final Auto model against forced runs with a passing answer."""
    trials = {}
    for row in rows:
        trials.setdefault((row["case"], row["repeat"]), {})[row["mode"]] = row

    eligible = matched = passed = 0
    for modes in trials.values():
        passing_models = {
            (row.get("provider_name"), row.get("configured_model"))
            for mode in MODES[:2]
            if (row := modes.get(mode))
            and row["outcome"] == "success"
            and row.get("quality_fields") == len(FIELDS)
            and not row.get("fallback_from")
            and row.get("provider_name")
            and row.get("configured_model")
        }
        if not passing_models:
            continue
        eligible += 1
        auto = modes.get("auto") or {}
        match = (auto.get("provider_name"), auto.get("configured_model")) in passing_models
        matched += match and auto.get("outcome") == "success"
        passed += auto.get("outcome") == "success" and auto.get("quality_fields") == len(FIELDS)
    return {
        "total_trials": len(trials),
        "trials_with_passing_candidate": eligible,
        "auto_selected_passing_candidate": matched,
        "auto_selected_passing_candidate_rate": matched / eligible if eligible else None,
        "auto_answers_passing_rubric_on_eligible_trials": passed,
    }


def measured_profiles(rows, *, require_all_fields=False):
    """Produce scoped profile candidates for review, never activate them."""
    groups = {}
    for row in rows:
        classification = row.get("classification") or {}
        if (
            row["mode"] not in MODES[:2]
            or row.get("outcome") != "success"
            or row.get("fallback_from")
            or classification.get("context") != "standalone"
            or classification.get("disposition") != "ready"
            or classification.get("requirements")
            or classification.get("secondary_intents")
            or classification.get("operation")
        ):
            continue
        key = (row.get("provider_name"), row.get("configured_model"), classification.get("intent"))
        if all(key):
            groups.setdefault(key, []).append(row)

    profiles = []
    for (provider, model, intent), observed in sorted(groups.items()):
        costs = [generation_cost(row) for row in observed]
        timing = [row.get("first_text_ms") for row in observed]
        if any(cost is None for cost in costs) or any(ms is None for ms in timing):
            continue
        profiles.append({
            "provider": provider,
            "model": model,
            "intent": intent,
            "samples": len({row["case"] for row in observed}),
            "quality": (
                sum(row["quality_fields"] == len(FIELDS) for row in observed) / len(observed)
                if require_all_fields
                else sum(row["quality_fields"] for row in observed) / (len(observed) * len(FIELDS))
            ),
            "generation_cost_usd": sum(costs) / len(costs),
            "first_text_p95_ms": percentile(observed, "first_text_ms", .95),
            "max_context_chars": max(row["classification"]["context_chars"] for row in observed),
        })
    return profiles

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--url", default="http://127.0.0.1:7126")
    parser.add_argument("--fixture", type=Path, default=FIXTURE)
    parser.add_argument("--warmup", type=int, default=1)
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument("--deployment", required=True, help="Gateway commit, release profile, machine and model/policy configuration")
    parser.add_argument("--local-generation-usd-per-hour", type=float)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.warmup < 0 or args.repeats < 1:
        parser.error("warmup must be nonnegative and repeats must be positive")
    if args.local_generation_usd_per_hour is not None and (
        not math.isfinite(args.local_generation_usd_per_hour) or args.local_generation_usd_per_hour < 0
    ):
        parser.error("local generation rate must be finite and nonnegative")
    fixture_bytes = args.fixture.read_bytes()
    fixture = json.loads(fixture_bytes)
    cases = fixture["cases"]
    if not cases or len({case["id"] for case in cases}) != len(cases):
        parser.error("fixture must contain cases with distinct IDs")
    for repeat in range(args.warmup):
        for case in cases:
            for mode in MODES:
                request_case(args.url, mode, case, repeat)
    rows = []
    for repeat in range(args.repeats):
        # Rotate the mode order to reduce systematic warm-cache and load bias.
        for index, case in enumerate(cases):
            offset = (index + repeat) % len(MODES)
            for mode in MODES[offset:] + MODES[:offset]:
                rows.append(request_case(args.url, mode, case, repeat))
    cost_error = None
    try:
        add_costs(args.url, rows)
    except (URLError, TimeoutError, OSError, ValueError, KeyError) as error:
        cost_error = type(error).__name__
    for row in rows:
        cost = row.get("cost_record")
        usage = row.get("generation_usage") or {}
        row["baseline_comparable"] = bool(
            cost and (usage.get("prompt_tokens", 0) or usage.get("completion_tokens", 0))
            and all(cost[key] not in {None, "", "none", "unknown"} for key in ("price_source", "baseline_source"))
        )
        if (
            args.local_generation_usd_per_hour is not None
            and row.get("gateway_generation_ms") is not None
            and row.get("provider") == "local"
            and not row.get("fallback_from")
        ):
            row["local_generation_assumption_usd"] = (
                args.local_generation_usd_per_hour * row["gateway_generation_ms"] / 3_600_000
            )
    report = {
        "dataset": fixture["name"],
        "dataset_sha256": hashlib.sha256(fixture_bytes).hexdigest(),
        "runner_commit": subprocess.check_output(
            ["git", "rev-parse", "HEAD"], cwd=FIXTURE.parent, text=True,
        ).strip(),
        "runner_machine": platform.platform(),
        "deployment": args.deployment,
        "sample_count": len(cases),
        "warmup_per_mode_and_case": args.warmup,
        "repeats_per_mode_and_case": args.repeats,
        "cost_source": "Gateway generation token estimates, not provider invoices",
        "cost_error": cost_error,
        "local_generation_usd_per_hour": args.local_generation_usd_per_hour,
        "summary": summarize(rows),
        "offline_replay": replay_baselines(rows),
        "routing_quality": routing_quality(rows),
        "measured_profile_candidates": measured_profiles(rows),
        "evidence_profile_candidates": measured_profiles(rows, require_all_fields=True),
        "requests": rows,
    }
    args.output.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")
    return 0 if report["summary"]["paired_case_ids"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
