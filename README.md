# Veilgate AI Gateway (Rust)

A privacy-first LLM gateway. Personal data is redacted before a request leaves
for a cloud model and restored in the answer; simple requests stay on a local
model, hard ones go to the cloud; every request is audited in a hash chain.

This is a Rust rewrite of [Veilgate](https://github.com/baihufox3210/Veilgate)
with the **same HTTP API, SQLite schema, environment variables, `routing.yaml`, encrypted
secrets (`enc:v1:` + `secret.key`) and audit chain**. A database created by the
Python version opens as is. The API reference, routing behavior and privacy
rules in the original README apply unchanged; `MIGRATION_NOTES.md` lists the few
deliberate differences (default port 7126, no `/docs`, no Presidio NER, ...).

## Quick start

### Docker

The dashboard (`frontend/`) is the unchanged one from the Python project; copy
that directory next to the `Dockerfile` before building.

```bash
cp .env.example .env        # optional
docker compose up -d --build
```

Open <http://localhost:7126>. The first account becomes the administrator.
Set up models on the dashboard's **Models** page. Data lives in the
`veilgate-data` volume (`veilgate.db` and `secret.key`; back them up together).

### From source

```bash
cargo run --release -p veilgate-cli -- serve      # HOST/PORT, default 0.0.0.0:7126
```

Point any OpenAI client at it:

```python
from openai import OpenAI
client = OpenAI(base_url="http://localhost:7126/v1", api_key="your-gateway-key")
client.chat.completions.create(model="veilgate-auto", messages=[{"role": "user", "content": "hi"}])
```

## Command line

```
veilgate serve
veilgate list-users
veilgate reset-password <username> [--password <new>]
veilgate make-admin <username>
veilgate check-routing [--limit N]
veilgate diagnose-analysis <message>... [--no-system-prompt] [--always-ask]
```

## Configuration

All settings are environment variables; see `.env.example` for the common ones
(Docker compose passes `.env` in). Several providers and routing rules:
`ROUTING_CONFIG=routing.yaml` (see `routing.example.yaml`).

## Layout

| Crate | Role |
|---|---|
| `veilgate-core` | shared types and errors |
| `veilgate-config` | settings and routing config |
| `veilgate-privacy` | PII detection, redaction, injection and output guards |
| `veilgate-providers` | OpenAI-compatible provider client (retries, thinking) |
| `veilgate-routing` | rule engine, circuit breaker, fallback |
| `veilgate-tools` | HTTP tools, MCP client, agent loop |
| `veilgate-store` | SQLite store, encryption, audit chain |
| `veilgate-services` | the gateway service, auth, budgets, pricing, OIDC |
| `veilgate-api` | axum routes and middleware |
| `veilgate-cli` | the `veilgate` binary |
| `veilgate-tests` | end-to-end tests against mock model servers |

## Development

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

CI runs the same checks plus `cargo deny` and the dashboard build.
Name detection (NER) is behind the `ner` feature of `veilgate-privacy` and is
an interface only: there is no Presidio for Rust.

## License

See `LICENSE`.
