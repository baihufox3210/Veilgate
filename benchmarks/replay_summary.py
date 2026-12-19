#!/usr/bin/env python3
"""Compare offline classifier coverage on the same prompts without gold labels."""

import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path

from compare import percentile


def load(path):
    rows = {}
    with path.open(encoding="utf-8") as results:
        for line in results:
            row = json.loads(line)
            if row["id"] in rows:
                raise ValueError(f"{path}: duplicate case ID {row['id']}")
            rows[row["id"]] = row
    if not rows:
        raise ValueError(f"{path}: empty replay")
    return rows


def summarize(rows):
    return {
        "cases": len(rows),
        "intents": Counter(row["classification"]["intent"] for row in rows),
        "dispositions": Counter(row["classification"]["disposition"] for row in rows),
        "classification_ms": {
            "p50": percentile(rows, "classification_ms", .5),
            "p95": percentile(rows, "classification_ms", .95),
        },
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    args = parser.parse_args()
    before, after = load(args.before), load(args.after)
    if before.keys() != after.keys():
        parser.error("replays must contain the same case IDs")
    buckets = defaultdict(lambda: {"before": [], "after": []})
    transitions = Counter()
    for case_id, original in before.items():
        revised = after[case_id]
        if any(original[key] != revised[key] for key in ("language", "multi_turn")):
            parser.error(f"case metadata differs for {case_id}")
        for group in ("overall", f"language:{original['language']}", "multi_turn" if original["multi_turn"] else "single_turn"):
            buckets[group]["before"].append(original)
            buckets[group]["after"].append(revised)
        old_intent = original["classification"]["intent"]
        new_intent = revised["classification"]["intent"]
        transitions[f"{old_intent} -> {new_intent}"] += 1
    print(json.dumps({
        "groups": {
            group: {version: summarize(rows) for version, rows in versions.items()}
            for group, versions in sorted(buckets.items())
        },
        "intent_transitions": transitions,
    }, indent=2))


if __name__ == "__main__":
    main()
