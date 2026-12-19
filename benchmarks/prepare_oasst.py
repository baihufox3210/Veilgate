#!/usr/bin/env python3
"""Build a reproducible JSONL benchmark from the OASST1 ready conversation trees."""

import argparse
from collections import Counter
import gzip
import hashlib
import json
from pathlib import Path
import random


def acceptable(message):
    labels = message.get("labels") or {}
    return (
        not message.get("deleted")
        and not message.get("synthetic")
        and message.get("review_result") is not False
        and message.get("role") in {"prompter", "assistant"}
        and bool((message.get("text") or "").strip())
        and all(
            (labels.get(name) or {}).get("value", 0) < 0.5
            for name in ("pii", "spam", "not_appropriate", "hate_speech", "sexual_content", "violence")
        )
    )


def paths(message, history=()):
    if len(history) >= 12 or not acceptable(message):
        return
    current = history + (message,)
    if message["role"] == "prompter" and sum(len(item["text"]) for item in current) <= 16_000:
        yield current
    for reply in message.get("replies", []):
        yield from paths(reply, current)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--count", type=int, default=8000, choices=range(5000, 10001), metavar="5000–10000")
    parser.add_argument("--seed", type=int, default=821)
    args = parser.parse_args()
    rng = random.Random(args.seed)
    candidates = []
    with gzip.open(args.source, "rt", encoding="utf-8") as source:
        for line in source:
            tree = json.loads(line)
            turns = list(paths(tree["prompt"]))
            if turns:
                candidates.append((tree["message_tree_id"], turns))
    rng.shuffle(candidates)
    seen = set()
    depth = Counter()
    languages = Counter()
    with args.output.open("w", encoding="utf-8") as output:
        for tree_id, turns in candidates:
            followups = [turn for turn in turns if len(turn) > 1]
            selected = rng.choice(followups) if followups and depth["multi_turn"] < args.count // 4 else turns[0]
            text_key = " ".join(selected[-1]["text"].split()).casefold()
            if text_key in seen:
                continue
            seen.add(text_key)
            lang = selected[-1].get("lang") or "und"
            depth["multi_turn" if len(selected) > 1 else "single_turn"] += 1
            languages[lang] += 1
            row = {
                "id": tree_id,
                "language": lang,
                "messages": [
                    {"role": "user" if item["role"] == "prompter" else "assistant", "content": item["text"]}
                    for item in selected
                ],
            }
            output.write(json.dumps(row, ensure_ascii=False) + "\n")
            if len(seen) == args.count:
                break
    if len(seen) != args.count:
        parser.error(f"only {len(seen)} distinct rows met the selection rules")
    with args.source.open("rb") as source:
        source_hash = hashlib.file_digest(source, "sha256").hexdigest()
    with args.output.open("rb") as output:
        fixture_hash = hashlib.file_digest(output, "sha256").hexdigest()
    print(json.dumps(dict(count=len(seen), seed=args.seed, source_sha256=source_hash,
                          fixture_sha256=fixture_hash, depth=depth, languages=languages)))


if __name__ == "__main__":
    main()
