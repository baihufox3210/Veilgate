#!/usr/bin/env python3
"""Extend disjoint DRCD fixtures with deterministic stress cases."""

import argparse
import hashlib
import json
from pathlib import Path

from compare import QA_NO_ANSWER, validate_cases
from prepare_drcd import context_blocks, inside_repo, normalize, order


def extend(fixture, seed, extra_per_scenario):
    prompt = (
        "請只根據下列段落回答問題。若找不到答案，只輸出「資料不足」。"
        "否則從段落逐字摘錄最短且完整的答案，只輸出該片段。\n\n"
    )
    originals = fixture["cases"]
    ranked = sorted(originals, key=lambda case: order(seed, "mixed", case["id"]))
    unanswerable, corrections = [], []
    for case in ranked:
        if len(unanswerable) < extra_per_scenario:
            # Ask for an invented identifier deliberately absent from the source.
            question = f"依段落所述，這個條目的資料索引「青松測試-{len(unanswerable) + 1}」對應哪個館藏編號？"
            unanswerable.append({
                **case, "id": f"{case['id']}-unanswerable", "question": question,
                "references": [QA_NO_ANSWER], "scenario": "unanswerable",
            })
        elif len(corrections) < extra_per_scenario:
            corrections.append({
                **case, "id": f"{case['id']}-correction", "scenario": "correction",
                "history": [
                    {"role": "user", "content": "我的問題是這個條目記載的日期嗎？先不要作答。"},
                    {"role": "assistant", "content": "我先等你確認最後的問題。"},
                    {"role": "user", "content": "更正，請以我下一則的問題與段落為準。"},
                ],
            })
        else:
            break
    if len(corrections) != extra_per_scenario:
        raise ValueError("not enough source cases for the requested stress cases")
    return {
        **fixture, "name": f"{fixture['name']}-mixed", "prompt": prompt,
        "provenance": {
            **fixture["provenance"], "mix_seed": seed,
            "authored_questions": len(originals), "derived_unanswerable": len(unanswerable),
            "derived_corrections": len(corrections),
        },
        "cases": [{**case, "scenario": "extractive"} for case in originals] + unanswerable + corrections,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--extra-per-scenario", type=int, required=True)
    parser.add_argument("--heldout-extra-per-scenario", type=int)
    parser.add_argument("--seed", type=int, default=2028)
    args = parser.parse_args()
    extras = {"development": args.extra_per_scenario, "heldout": args.heldout_extra_per_scenario}
    if extras["heldout"] is None:
        extras["heldout"] = args.extra_per_scenario
    if min(extras.values()) < 0 or inside_repo(args.output):
        parser.error("provide a nonnegative stress case count and an output outside the repository")
    args.output.mkdir(parents=True, exist_ok=True)
    fixtures = []
    for split in ("development", "heldout"):
        input_path = args.source / f"drcd-{split}.json"
        source = json.loads(input_path.read_bytes())
        fixture = extend(source, args.seed, extras[split])
        fixture["provenance"]["original_fixture_sha256"] = hashlib.sha256(input_path.read_bytes()).hexdigest()
        validate_cases(fixture["cases"], "qa")
        fixtures.append(fixture)
    development, heldout = [fixture["cases"] for fixture in fixtures]
    if context_blocks(development) & context_blocks(heldout) or (
        {normalize(case["title"]) for case in development} & {normalize(case["title"]) for case in heldout}
    ):
        parser.error("mixed fixtures overlap by title or passage")
    for fixture in fixtures:
        path = args.output / f"drcd-{fixture['split']}.json"
        with path.open("x", encoding="utf-8") as output:
            json.dump(fixture, output, ensure_ascii=False, indent=2)
        print(f"{path}: {len(fixture['cases'])} cases")


if __name__ == "__main__":
    main()
