# Claude Code and Codex as Veilgate providers

Run the adapter on the same host as Veilgate, with Python 3.11+ and the Claude Code
and Codex CLIs installed. Log in to each CLI as the user running the adapter.
The adapter listens on `127.0.0.1:18799` and uses a separate bearer token
shared with Veilgate. It does not read or export your CLI login tokens.

Set a random `VEILGATE_CLI_PROXY_KEY` in the environment of both processes:

```sh
export VEILGATE_CLI_PROXY_KEY="$(python3 -c 'import secrets; print(secrets.token_urlsafe(32))')"
python3 integrations/cli_provider.py &
ROUTING_CONFIG=integrations/cli-auto.example.yaml REQUEST_TIMEOUT=105 MAX_RETRIES=0 \
  veilgate serve --host 127.0.0.1
```

The example expects Gemma at `http://127.0.0.1:18797/v1` with the
`gemma-4-E4B-it` alias. Adjust the URL and model for your local server. A
Veilgate instance in a container has its own loopback interface. Run the example
on the host, or put the processes in the same network namespace.

The CLI provider is classified as **cloud** even though its HTTP endpoint is
on loopback. Veilgate analyzes and masks prompts before sending them, and its
local-only/privacy policies still apply. Only text is supported. The CLIs answer
from the supplied conversation in a temporary directory without workspace
tools. The adapter buffers each CLI answer before sending it to the gateway.
The CLIs choose their own generation settings. Calls requiring a hard
`max_tokens` or `max_completion_tokens` limit, including Veilgate
per-request cloud budget reservations, are unsupported.

Auto starts with the local model on a fresh task. The example enables learned
routing so later decisions account for feedback, cost, and response latency.
If the current answer fails review, use the app's regenerate action or issue
an Auto request with the previous request ID in `replaces`. Veilgate itself picks
the next eligible model. Submit feedback for the previous answer to help
routing learn across requests. A successful HTTP response by itself is not a
quality signal.

```sh
python3 benchmarks/single_question.py --question-file question.txt --rate
python3 benchmarks/single_question.py --question-file question.txt --replaces PREVIOUS_REQUEST_ID --rate
```

Use `VEILGATE_BENCH_KEY` if Veilgate requires a key. The example includes
Claude Haiku, Claude Sonnet and GPT-6.2 Sol in Auto, and exposes GPT-6 Luna
under its explicit model ID. Add Luna to `defaults.cloud` to let Auto consider
it as well.

Veilgate's usage report estimates cost using configured input and output
rates. The adapter also emits one usage record per successful CLI call, with
cached tokens and the Claude Code list-price estimate when provided. These
records do not include prompts or answers. Subscription usage and the gateway
estimate may differ from the amount charged to your account.

## Spark benchmark profile

[spark-benchmark.example.yaml](spark-benchmark.example.yaml) registers the
existing `gemma-4-12b` service on Spark as `spark-gemma-4-12b`. It is a
candidate for generation. Local analysis and privacy-restricted requests
still use the local model. The SSH forward binds only to loopback. Starting it
does not load or restart a model on Spark.

```sh
ssh -NT -L 127.0.0.1:18810:127.0.0.1:8001 spark-ts
```

In a second shell, set `VEILGATE_SPARK_PROXY_KEY` to the existing endpoint's
key if it requires one. The loopback endpoint checked for this profile was
unauthenticated, so a nonempty placeholder is sufficient there. Use a new
database and port for the benchmark instead of changing a shared gateway:

```sh
tmp_dir="$(mktemp -d)"
VEILGATE_SPARK_PROXY_KEY=local \
  USAGE_DB_PATH="$tmp_dir/usage.db" \
  ROUTING_CONFIG=integrations/spark-benchmark.example.yaml \
  veilgate serve --host 127.0.0.1 --port 18811
```

Once Spark's operator has a window available, select `spark-gemma-4-12b` by
name for the QA and coding comparison. This profile does not declare a
per-token price for the shared machine. Do not interpret an unknown price as
zero total compute cost.
