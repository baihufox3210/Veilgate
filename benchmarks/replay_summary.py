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


def intent_metrics(pairs):
    counts = Counter(pairs)
    intent_scores = {}
    for label in sorted({expected for expected, _ in counts}):
        gold = sum(count for (expected, _), count in counts.items() if expected == label)
        predicted = sum(count for (_, actual), count in counts.items() if actual == label)
        intent_scores[label] = 2 * counts[label, label] / (gold + predicted)
    return {
        "cases": sum(counts.values()),
        "intent_macro_f1": sum(intent_scores.values()) / len(intent_scores) if intent_scores else None,
        "intent_f1_by_label": intent_scores,
        "intent_confusion": {
            label: {actual: count for (gold, actual), count in sorted(counts.items()) if gold == label}
            for label in intent_scores
        },
    }


def score_labels(replay, labels):
    groups = defaultdict(list)
    fields = ("intent", "context", "requirements")
    for case_id, row in labels.items():
        expected = row.get("expected", {})
        if any(field not in expected for field in fields):
            raise ValueError(f"{case_id}: expected intent, context and requirements labels")
        record = replay[case_id]
        pair = expected, record["classification"]
        groups["overall"].append(pair)
        groups[f"language:{record['language']}"].append(pair)
        groups["multi_turn" if record["multi_turn"] else "single_turn"].append(pair)
        if row.get("slice"):
            groups[f"label_slice:{row['slice']}"].append(pair)

    def score_group(pairs):
        return {
            **intent_metrics((expected["intent"], actual["intent"]) for expected, actual in pairs),
            "field_accuracy": {
                "intent": sum(expected["intent"] == actual["intent"] for expected, actual in pairs) / len(pairs),
                "context": sum(expected["context"] == actual["context"] for expected, actual in pairs) / len(pairs),
                "requirements": sum(
                    set(expected["requirements"]) == set(actual["requirements"])
                    for expected, actual in pairs
                ) / len(pairs),
            },
        }

    return {group: score_group(pairs) for group, pairs in sorted(groups.items())}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("before", type=Path)
    parser.add_argument("after", type=Path)
    parser.add_argument("--labels", type=Path, help="Held-out JSONL labels keyed by case ID")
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
    report = {
        "groups": {
            group: {version: summarize(rows) for version, rows in versions.items()}
            for group, versions in sorted(buckets.items())
        },
        "intent_transitions": transitions,
    }
    if args.labels:
        labels = load(args.labels)
        if not labels.keys() <= before.keys():
            parser.error("labels contain IDs absent from the replays")
        report["labeled_subset"] = {
            "before": score_labels(before, labels),
            "after": score_labels(after, labels),
        }
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
