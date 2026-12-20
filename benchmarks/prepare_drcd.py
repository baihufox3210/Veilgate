#!/usr/bin/env python3
"""Build DRCD extractive QA fixtures for compare.py from the official development and test files."""

import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import re
import subprocess
import unicodedata

ROOT = Path(__file__).resolve().parent.parent
PROMPT = (
    "請只根據下列段落回答問題。從段落中逐字複製最短且完整的答案片段，"
    "只輸出該片段，不要加上解釋、引號、標點或其他文字。\n\n"
)
SOURCES = (("development", "dev"), ("heldout", "test"))


def normalize(text):
    text = unicodedata.normalize("NFKC", text).casefold()
    return "".join(char for char in text if unicodedata.category(char)[0] not in "PZSC")


def digest(data):
    return hashlib.sha256(data).hexdigest()


def order(seed, role, value):
    return digest(f"{seed}\0{role}\0{value}".encode())


def questions(articles):
    for article in articles:
        for index, paragraph in enumerate(article["paragraphs"]):
            for qa in paragraph["qas"]:
                yield article, index, qa


def long_context(paragraphs, index, limit):
    start = end = index
    size = len(paragraphs[index]["context"])
    while True:
        grown = False
        for candidate in (end + 1, start - 1):
            if not 0 <= candidate < len(paragraphs):
                continue
            added = len(paragraphs[candidate]["context"]) + 2
            if size + added <= limit:
                size += added
                start, end = min(start, candidate), max(end, candidate)
                grown = True
        if not grown:
            break
    if start == end:
        return None
    return "\n\n".join(paragraph["context"] for paragraph in paragraphs[start:end + 1])


def eligible(article, index, qa, duplicates):
    context = article["paragraphs"][index]["context"]
    references = [answer.get("text") for answer in qa.get("answers") or []]
    return (
        isinstance(qa.get("question"), str)
        and normalize(qa["question"])
        and normalize(qa["question"]) not in duplicates
        and references
        and all(isinstance(text, str) and normalize(text) and text in context for text in references)
    )


def short_evidence(context, answers, limit):
    """Keep complete sentences spanning all annotated answers."""
    spans = []
    for answer in answers:
        start, text = answer["answer_start"], answer["text"]
        if not isinstance(start, int) or context[start:start + len(text)] != text:
            return None
        spans.append((start, start + len(text)))
    start = min(begin for begin, _ in spans)
    end = max(stop for _, stop in spans)
    boundaries = [0, *(match.end() for match in re.finditer(r"[。！？；\n]", context)), len(context)]
    left = max(boundary for boundary in boundaries if boundary <= start)
    right = min(boundary for boundary in boundaries if boundary >= end)
    excerpt = context[left:right].strip()
    return excerpt if len(excerpt) <= limit else None


def select(articles, role, count, args, allowed, shared_titles, duplicates):
    short_target = count // 2
    long_target = count - short_target
    cases = []
    stats = Counter()
    slices = Counter()
    ranked = sorted(articles, key=lambda article: order(args.seed, role, article.get("id", article["title"])))
    for article in ranked:
        title = normalize(article["title"])
        if title not in allowed:
            stats["articles_not_allowlisted"] += 1
            continue
        if title in shared_titles:
            stats["articles_shared_between_sources"] += 1
            continue
        taken = 0
        items = sorted(questions([article]), key=lambda item: order(args.seed, role, item[2]["id"]))
        for _, index, qa in items:
            if taken == args.per_article or len(cases) == count:
                break
            if not eligible(article, index, qa, duplicates):
                stats["questions_ineligible"] += 1
                continue
            paragraph = article["paragraphs"][index]["context"]
            extended = long_context(article["paragraphs"], index, args.long_chars)
            short = paragraph
            if args.short_evidence_chars:
                short = short_evidence(paragraph, qa["answers"], args.short_evidence_chars)
            if extended and len(extended) >= args.min_long_chars and slices["long"] < long_target:
                name, context = "long", extended
            elif short and slices["short"] < short_target:
                name, context = "short", short
            else:
                stats["questions_slice_full"] += 1
                continue
            cases.append({
                "id": f"drcd-{role}-{qa['id']}",
                "slice": name,
                "source_id": qa["id"],
                "title": article["title"],
                "paragraph_index": index,
                "context_chars": len(context),
                "context": context,
                "question": qa["question"],
                "references": [answer["text"] for answer in qa["answers"]],
            })
            slices[name] += 1
            taken += 1
        if len(cases) == count:
            break
    return cases, stats


def inside_repo(path):
    resolved = path.resolve()
    return resolved == ROOT or ROOT in resolved.parents


def context_blocks(cases):
    return {
        block
        for case in cases
        for text in case["context"].split("\n\n")
        if (block := normalize(text))
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dev", type=Path, required=True, help="Official DRCD_dev.json")
    parser.add_argument("--test", type=Path, required=True, help="Official DRCD_test.json")
    parser.add_argument("--source-revision", required=True, help="Upstream DRCD commit or release")
    parser.add_argument("--source-url", required=True)
    parser.add_argument("--allowlist", type=Path, action="append",
                        help="Reviewed JSON with name and permitted article titles; repeat to combine")
    parser.add_argument("--list-titles", action="store_true", help="Print candidate titles for review and exit")
    parser.add_argument("--output-dir", type=Path)
    parser.add_argument("--dev-count", type=int, default=60)
    parser.add_argument("--holdout-count", type=int, default=120)
    parser.add_argument("--per-article", type=int, default=2)
    parser.add_argument("--long-chars", type=int, default=3000)
    parser.add_argument("--min-long-chars", type=int, default=0)
    parser.add_argument("--short-evidence-chars", type=int, default=0,
                        help="Limit the short tier to complete reference-bearing sentences")
    parser.add_argument("--exclude-fixture", type=Path, action="append", default=[],
                        help="Exclude articles and normalized questions from an earlier evaluation")
    parser.add_argument("--split-shared-articles", action="store_true",
                        help="Assign each shared article to only one source split")
    parser.add_argument("--seed", type=int, default=2026)
    args = parser.parse_args()
    if min(args.dev_count, args.holdout_count, args.per_article) < 2 or args.long_chars < 1:
        parser.error("counts must be at least 2 and long context size positive")
    if not 0 <= args.min_long_chars <= args.long_chars or args.short_evidence_chars < 0:
        parser.error("invalid context length bounds")
    if args.short_evidence_chars and args.min_long_chars <= args.short_evidence_chars:
        parser.error("the short evidence and long context bounds must be disjoint")
    paths = {"dev": args.dev, "test": args.test}
    raw = {role: path.read_bytes() for role, path in paths.items()}
    articles = {role: json.loads(data)["data"] for role, data in raw.items()}
    titles = {role: {normalize(article["title"]) for article in items} for role, items in articles.items()}
    shared_titles = titles["dev"] & titles["test"]
    counts = Counter(
        normalize(qa["question"]) for items in articles.values() for _, _, qa in questions(items)
        if isinstance(qa.get("question"), str)
    )
    duplicates = {text for text, total in counts.items() if total > 1}
    excluded = set()
    exclusions = []
    for path in args.exclude_fixture:
        data = path.read_bytes()
        exclusions.append(digest(data))
        for case in json.loads(data)["cases"]:
            excluded.add(normalize(case["title"]))
            duplicates.add(normalize(case["question"]))
    if args.list_titles:
        print(json.dumps({
            role: sorted(
                {article["title"] for article in items if normalize(article["title"]) not in shared_titles}
            ) for role, items in articles.items()
        }, ensure_ascii=False, indent=2))
        return 0
    if not args.allowlist or not args.output_dir:
        parser.error("--allowlist and --output-dir are required to build fixtures")
    if inside_repo(args.output_dir):
        parser.error("write DRCD fixtures outside the git repository")
    allowlist_bytes = [path.read_bytes() for path in args.allowlist]
    allowlists = [json.loads(data) for data in allowlist_bytes]
    if any(not entry.get("name") or not entry.get("titles") for entry in allowlists):
        parser.error("each allowlist needs a name and nonempty titles")
    allowed = {normalize(title) for entry in allowlists for title in entry["titles"]}
    builder = {
        "commit": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
        "source_sha256": digest(Path(__file__).read_bytes()),
    }
    fixtures = {}
    for split, role in SOURCES:
        count = args.dev_count if split == "development" else args.holdout_count
        blocked = shared_titles
        if args.split_shared_articles:
            blocked = {
                title for title in shared_titles
                if ("dev" if int(order(args.seed, "article-split", title), 16) % 2 == 0 else "test") != role
            }
        cases, stats = select(articles[role], role, count, args, allowed, blocked | excluded, duplicates)
        if len({case["id"] for case in cases}) != len(cases):
            parser.error(f"{split}: duplicate DRCD question IDs")
        if len(cases) != count:
            parser.error(f"{split}: only {len(cases)} of {count} eligible questions")
        fixtures[split] = {
            "name": f"drcd-{split}-{args.source_revision[:12]}-seed{args.seed}",
            "kind": "qa",
            "split": split,
            "prompt": PROMPT,
            "provenance": {
                "source": "DRCD",
                "license": "CC-BY-SA-3.0",
                "source_url": args.source_url,
                "source_revision": args.source_revision,
                "source_file": paths[role].name,
                "source_sha256": digest(raw[role]),
                "counterpart_sha256": digest(raw["test" if role == "dev" else "dev"]),
                "allowlist_name": ", ".join(entry["name"] for entry in allowlists),
                "allowlist_sha256": digest(b"\n".join(allowlist_bytes)),
                "seed": args.seed,
                "per_article": args.per_article,
                "long_context_chars": args.long_chars,
                "min_long_context_chars": args.min_long_chars,
                "short_evidence_chars": args.short_evidence_chars,
                "excluded_fixture_sha256": exclusions,
                "shared_titles_excluded": len(blocked),
                "split_shared_articles": args.split_shared_articles,
                "duplicate_questions_excluded": len(duplicates),
                "selection_stats": dict(stats),
                "slices": dict(Counter(case["slice"] for case in cases)),
                "articles": len({case["title"] for case in cases}),
                "builder": builder,
            },
            "cases": cases,
        }
    development, heldout = (fixtures[split]["cases"] for split, _ in SOURCES)
    if context_blocks(development) & context_blocks(heldout):
        parser.error("development and heldout share normalized passage text")
    if any((args.output_dir / f"drcd-{split}.json").exists() for split in fixtures):
        parser.error("output fixtures already exist")
    args.output_dir.mkdir(parents=True, exist_ok=True)
    summary = {}
    for split, fixture in fixtures.items():
        data = (json.dumps(fixture, ensure_ascii=False, indent=2) + "\n").encode()
        path = args.output_dir / f"drcd-{split}.json"
        with path.open("xb") as output:
            output.write(data)
        summary[split] = {
            "path": str(path), "sha256": digest(data), "cases": len(fixture["cases"]),
            **fixture["provenance"]["slices"],
        }
    print(json.dumps(summary, ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
