#!/usr/bin/env python3
"""Append LLM-written multi-fact questions to a DRCD fixture after answer verification."""

import argparse
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
from pathlib import Path
import re
import urllib.request

from compare import qa_tokens, validate_cases
from prepare_drcd import inside_repo, normalize, order

GENERATE = (
    "請根據下列段落寫一個閱讀理解問題。問題必須需要綜合段落中兩處以上資訊、比較數字，或排除段落中的干擾選項才能回答。"
    "答案必須是段落中逐字出現的最短完整片段，只含一個明確答案，且問題文字不能包含答案。"
    "只輸出 JSON：{\"question\":\"...\",\"answer\":\"...\"}。\n\n段落：\n"
)
SOLVE = (
    "請只根據下列段落回答問題。若找不到答案，只輸出「資料不足」。"
    "否則從段落逐字摘錄最短且完整的答案，只輸出該片段。\n\n"
)


def valid_candidate(passage, question, answer, seen):
    return (
        isinstance(question, str) and isinstance(answer, str)
        and bool(qa_tokens(answer)) and len(qa_tokens(answer)) <= 20
        and answer in passage
        and normalize(answer) not in normalize(question)
        and normalize(question) not in seen
    )


def agrees(answer, solved):
    return qa_tokens(answer) == qa_tokens(solved)


def complete(args, model, prompt, extra=None):
    body = {"model": model, "max_tokens": 1500, "messages": [{"role": "user", "content": prompt}], **(extra or {})}
    request = urllib.request.Request(
        f"{args.url}/v1/chat/completions", json.dumps(body).encode(),
        {"content-type": "application/json", "authorization": f"Bearer {args.key}"},
    )
    for _ in range(3):
        try:
            with urllib.request.urlopen(request, timeout=180) as response:
                return json.load(response)["choices"][0]["message"].get("content") or ""
        except Exception:
            continue
    return ""


def attempt(args, case, seen):
    text = complete(args, args.generator_model, GENERATE + case["context"])
    match = re.search(r"\{.*\}", text, re.S)
    try:
        item = json.loads(match.group(0)) if match else {}
    except json.JSONDecodeError:
        return None
    question, answer = item.get("question"), item.get("answer")
    if not valid_candidate(case["context"], question, answer, seen):
        return None
    solved = complete(
        args, args.verifier_model, f"{SOLVE}段落：\n{case['context']}\n\n問題：{question}",
        {"thinking": {"type": "disabled"}},
    )
    if not agrees(answer, solved):
        return None
    return {
        "id": f"{case['id']}-hard", "slice": case["slice"], "source_id": case["source_id"],
        "title": case["title"], "paragraph_index": case["paragraph_index"],
        "context_chars": case["context_chars"], "context": case["context"],
        "question": question.strip(), "references": [answer, answer], "scenario": "hard_generated",
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("fixture", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--count", type=int, required=True)
    parser.add_argument("--url", default="http://127.0.0.1:4000")
    parser.add_argument("--key-file", type=Path, required=True)
    parser.add_argument("--generator-model", default="claude-sonnet-5-5")
    parser.add_argument("--verifier-model", default="claude-haiku-5-5")
    parser.add_argument("--min-chars", type=int, default=500)
    parser.add_argument("--workers", type=int, default=4)
    parser.add_argument("--rounds", type=int, default=4)
    parser.add_argument("--seed", type=int, default=2029)
    args = parser.parse_args()
    if args.count < 1 or inside_repo(args.output) or args.output.exists():
        parser.error("provide a positive count and a new output path outside the repository")
    args.key = args.key_file.read_text().strip()
    source = json.loads(args.fixture.read_bytes())
    seen = {normalize(case["question"]) for case in source["cases"]}
    pool, contexts = [], set()
    for case in sorted(source["cases"], key=lambda item: order(args.seed, "hard", item["id"])):
        if case.get("scenario") == "extractive" and case["context_chars"] >= args.min_chars and case["context"] not in contexts:
            contexts.add(case["context"])
            pool.append(case)
    accepted, done, tried = [], set(), 0
    with ThreadPoolExecutor(args.workers) as executor:
        for _ in range(args.rounds):
            waiting = [case for case in pool if case["id"] not in done]
            for start in range(0, len(waiting), args.workers * 4):
                batch = waiting[start:start + args.workers * 4]
                tried += len(batch)
                for case, result in zip(batch, executor.map(lambda item: attempt(args, item, seen), batch)):
                    if result and len(accepted) < args.count and normalize(result["question"]) not in seen:
                        seen.add(normalize(result["question"]))
                        accepted.append(result)
                        done.add(case["id"])
                print(f"tried {tried} accepted {len(accepted)}", flush=True)
                if len(accepted) == args.count:
                    break
            if len(accepted) == args.count:
                break
    if len(accepted) != args.count:
        parser.error(f"only {len(accepted)} of {args.count} questions passed verification")
    fixture = {
        **source,
        "provenance": {
            **source["provenance"],
            "generated_hard": len(accepted), "generator_model": args.generator_model,
            "verifier_model": args.verifier_model, "generation_seed": args.seed,
            "generation_candidates_tried": tried,
            "pre_generation_fixture_sha256": hashlib.sha256(args.fixture.read_bytes()).hexdigest(),
        },
        "cases": source["cases"] + accepted,
    }
    validate_cases(fixture["cases"], "qa")
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with args.output.open("x", encoding="utf-8") as output:
        json.dump(fixture, output, ensure_ascii=False, indent=2)
    print(f"{args.output}: {len(fixture['cases'])} cases")


if __name__ == "__main__":
    main()
