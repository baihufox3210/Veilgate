#!/usr/bin/env python3
"""Ask one question through Veilgate and report the recorded API cost."""

import argparse
from decimal import Decimal
import json
from pathlib import Path
import sys
from urllib.error import HTTPError, URLError

from compare import add_costs, generation_cost, http, request_case


def cost(row):
    cloud_attempts = [a for a in row["generation_attempts"] if a["provider"] == "cloud"]
    if not cloud_attempts and row.get("provider") != "cloud":
        # Reaching the result or a gateway error accounts for the whole request.
        if ("answer" in row or row.get("gateway_error")) and row.get("cost_record") is not None:
            return Decimal(0), True
        return None, False

    record = row.get("cost_record") or {}
    if record.get("price_source") == "estimated":
        return Decimal(str(record["cost_usd"])), False
    if row.get("provider") == "cloud" and (amount := generation_cost(row)) is not None:
        return Decimal(str(amount)), len(cloud_attempts) == 1
    return None, False


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--url", default="http://127.0.0.1:7126")
    prompt = parser.add_mutually_exclusive_group(required=True)
    prompt.add_argument("--question")
    prompt.add_argument("--question-file", type=Path)
    parser.add_argument("--mode", choices=("auto", "local", "cloud"), default="auto")
    parser.add_argument("--model", action="append", help="Repeat to compare configured model IDs")
    parser.add_argument("--replaces", help="Request ID of the previous answer to regenerate with Auto")
    parser.add_argument("--rate", action="store_true", help="Interactively score each answer")
    args = parser.parse_args()
    if args.replaces and (args.mode != "auto" or args.model):
        parser.error("--replaces requires Auto without a named model")
    try:
        question = args.question if args.question is not None else args.question_file.read_text()
        if not question.strip():
            parser.error("the question must not be empty")
        if args.rate and not sys.stdin.isatty():
            parser.error("--rate requires an interactive terminal")

        # Check that this run can read its billing records before making model calls.
        with http(args.url, "/v1/veilgate/requests?limit=1") as response:
            json.load(response)["data"]
    except (OSError, ValueError, KeyError) as error:
        print(f"Cannot start benchmark: {error}", file=sys.stderr)
        return 1

    case = {"id": "question", "messages": [{"role": "user", "content": question}]}
    rows = []
    for model in args.model or [None]:
        row = request_case(
            args.url, args.mode, case, 1, kind="question", model=model, save_answers=True,
            replaces=args.replaces,
        )
        row["requested_model"] = model
        rows.append(row)
        if args.rate and "answer" in row:
            print(f'\n{row["model"]}:\n{row["answer"]}', file=sys.stderr)
            print("Score [c]orrect, [p]artially correct, [i]ncorrect, [Enter] skip: ",
                  end="", file=sys.stderr, flush=True)
            score = sys.stdin.readline().strip().lower()
            row["score"] = {"c": "correct", "p": "partially_correct", "i": "incorrect"}.get(score)
            if score in {"c", "i"}:
                try:
                    with http(args.url, "/v1/veilgate/feedback", {
                        "request_id": row["request_id"],
                        "rating": 1 if score == "c" else -1,
                    }):
                        pass
                except (HTTPError, URLError, TimeoutError) as error:
                    row["feedback_error"] = str(error)

    try:
        add_costs(args.url, rows)
    except (OSError, ValueError, KeyError) as error:
        print(f"Could not retrieve all billing records: {error}", file=sys.stderr)

    subtotal = Decimal(0)
    all_priced = True
    for row in rows:
        amount, complete = cost(row)
        if amount is not None:
            subtotal += amount
        all_priced &= complete
        row["api_cost_usd"] = str(amount) if amount is not None else None
        row["cost_complete"] = complete

    print(json.dumps({
        "runs": rows,
        "known_or_estimated_api_cost_usd": str(subtotal),
        "total_api_cost_usd": str(subtotal) if all_priced else None,
    }, ensure_ascii=False, indent=2))
    return int(not all_priced or any("answer" not in row or "feedback_error" in row for row in rows))


if __name__ == "__main__":
    sys.exit(main())
