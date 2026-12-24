#!/usr/bin/env python3
"""Score classification and clarification on a fixed, synthetic conversation set."""

import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import platform
import subprocess
import time
from urllib.error import URLError

from compare import http, percentile
from replay_summary import intent_metrics

DEFAULT_FIXTURE = Path(__file__).with_name("request_classification.json")


def run_case(base, case, repeat, expect_clarification):
    row = {
        "case": case["id"], "repeat": repeat, "outcome": "no_analysis",
        "expected_intent": case["expected"].get("intent"), "slice": case.get("slice"),
    }
    started = time.monotonic()
    try:
        with http(base, "/v1/veilgate/chat/stream", {
            "provider_selection": "local",
            "messages": case["messages"],
        }) as response:
            for line in response:
                event = json.loads(line)
                kind = event.get("type")
                if kind == "error":
                    code = event.get("code", "GatewayError")
                    row.update(outcome="early_error", error=code)
                    if expect_clarification and code == "ClarificationRequired":
                        row["outcome"] = "clarified"
                    break
                if kind != "analysis_completed":
                    continue
                actual = event.get("classification")
                if not isinstance(actual, dict):
                    row["outcome"] = "classification_missing"
                    break
                differences = {
                    field: {"expected": expected, "actual": actual.get(field), "present": field in actual}
                    for field, expected in case["expected"].items()
                    if field not in actual or actual[field] != expected
                }
                row.update(
                    outcome="unexpected_analysis" if expect_clarification else
                    ("mismatch" if differences else "match"),
                    classification=actual,
                    differences=differences,
                    classification_ms=event.get("classification_ms"),
                    analysis_ms=event.get("analysis_ms"),
                )
                break
    except (URLError, OSError, ValueError, TypeError) as error:
        row.update(outcome="request_error", error=type(error).__name__)
    row["elapsed_ms"] = (time.monotonic() - started) * 1000
    return row


def summarize(rows):
    outcomes = Counter(row["outcome"] for row in rows)
    by_case = {}
    for row in rows:
        by_case.setdefault(row["case"], Counter())[row["outcome"]] += 1

    def compare_intent(group):
        rules, model, hybrid = [], [], []
        for row in group:
            expected = row.get("expected_intent")
            if expected is None:
                continue
            classification = row.get("classification") or {}
            effective = classification.get("intent", "unknown")
            rule = "unknown" if classification.get("intent_source") == "local_model" else effective
            suggested = classification.get("model_intent", "unknown")
            rules.append((expected, rule))
            model.append((expected, suggested))
            hybrid.append((expected, effective))
        return {
            "rules": intent_metrics(rules),
            "model": intent_metrics(model),
            "effective": intent_metrics(hybrid),
            "model_coverage": sum(actual != "unknown" for _, actual in model),
        }

    return {
        "outcomes": outcomes,
        "observed": len(rows),
        "passed": outcomes["match"] + outcomes["clarified"],
        "field_mismatches": Counter(
            field for row in rows for field in row.get("differences", {})
        ),
        "by_case": by_case,
        "intent_comparison": {
            "overall": compare_intent(rows),
            "slices": {
                name: compare_intent(row for row in rows if row.get("slice") == name)
                for name in sorted({row["slice"] for row in rows if row.get("slice")})
            },
        },
        "latency_ms": {
            field: {
                "observed": sum(row.get(field) is not None for row in rows),
                "p50": percentile(rows, field, .5),
                "p95": percentile(rows, field, .95),
            }
            for field in ("classification_ms", "analysis_ms", "elapsed_ms")
        },
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--url", default="http://127.0.0.1:7126")
    parser.add_argument("--fixture", type=Path, default=DEFAULT_FIXTURE)
    parser.add_argument("--deployment", required=True)
    parser.add_argument("--warmup", type=int, default=1)
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument("--expect-clarification", action="store_true",
                        help="Expect the early clarification response for missing context")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.warmup < 0 or args.repeats < 1:
        parser.error("warmup must be nonnegative and repeats must be positive")
    raw = args.fixture.read_bytes()
    fixture = json.loads(raw)
    cases = fixture["cases"]
    if not cases or len({case["id"] for case in cases}) != len(cases):
        parser.error("fixture must contain cases with unique IDs")

    def requires_prompt(case):
        return args.expect_clarification and case["expected"].get("disposition") == "needs_clarification"

    for repeat in range(args.warmup):
        for case in cases:
            run_case(args.url, case, repeat, requires_prompt(case))
    rows = [
        run_case(args.url, case, repeat, requires_prompt(case))
        for repeat in range(args.repeats)
        for case in cases
    ]
    summary = summarize(rows)
    report = {
        "dataset": fixture["name"],
        "dataset_sha256": hashlib.sha256(raw).hexdigest(),
        "runner_commit": subprocess.check_output(
            ["git", "rev-parse", "HEAD"], cwd=DEFAULT_FIXTURE.parent, text=True
        ).strip(),
        "runner_machine": platform.platform(),
        "deployment": args.deployment,
        "warmup": args.warmup,
        "repeats": args.repeats,
        "expect_clarification": args.expect_clarification,
        "summary": summary,
        "requests": rows,
    }
    args.output.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n")
    print(f"{summary['passed']}/{summary['observed']} passed. Report: {args.output}")
    return 0 if summary["passed"] == summary["observed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
