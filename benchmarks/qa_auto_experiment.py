#!/usr/bin/env python3
"""Evaluate evidence routing and local-first escalation under a shared model budget."""

import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import random
import re

from prepare_drcd import context_blocks, normalize
from qa_routing import paired
from compare import request_case

WEIGHTS = (0.0, 0.25, 0.5, 0.75, 1.0)
POLICY = {"policy_redirected", "policy_denied"}


def pairs(text):
    chars = text.lower()
    return {(a, b) for a, b in zip(chars, chars[1:]) if a.isalnum() and b.isalnum()}


def features(case):
    question = pairs(case["question"])
    scores = sorted(
        (len(question & pairs(sentence)) for sentence in re.split(r"[。！？；\n.!?;]", case["context"])),
        reverse=True,
    )
    best, second = (scores + [0, 0])[:2]
    passage_chars = len(case["context"].strip())
    return passage_chars, (best - second) / max(1, len(question))


def priority(case, weight):
    length, margin = features(case)
    return (1 - weight) * min(1, length / 1500) + weight * (1 - margin)


def eligible(case, modes):
    classification = modes["local"].get("classification") or {}
    return (
        modes["cloud"]["outcome"] not in POLICY
        and classification.get("intent") == "grounded_qa"
        and classification.get("intent_source") == "rules"
        and classification.get("context") == "standalone"
        and classification.get("disposition") == "ready"
        and not any(classification.get(k) for k in ("requirements", "operation", "secondary_intents"))
    )


def escalation_reason(row):
    if row["outcome"] != "success":
        return "local_failed"
    if status := row.get("grounded_answer_check"):
        return None if status == "verbatim" else status
    if row.get("finish_reason") == "length":
        return "truncated"
    if row.get("answer_empty"):
        return "empty"
    if row.get("qa_abstained"):
        return "abstained"
    if not row.get("qa_answer_in_passage"):
        return "not_verbatim"
    if row.get("answer_tokens", 0) > 6:
        return "long_verbatim"
    return None


def should_retry(case, row, abstention):
    reason = escalation_reason(row)
    if reason == "abstained":
        if abstention == "never":
            return False
        if abstention == "when_evidence_exists":
            return bool(pairs(case["question"]) & pairs(case["context"]))
    return reason is not None


def ranking(cases, trials, strategy, weight, abstention="always"):
    ranked = [
        (priority(case, weight), case_id)
        for case_id, case in cases.items()
        if eligible(case, trials[case_id]) and (
            strategy != "cascade" or should_retry(case, trials[case_id]["local"], abstention)
        )
    ]
    ranked.sort(key=lambda item: (
        strategy == "cascade" and escalation_reason(trials[item[1]]["local"]) == "long_verbatim",
        -item[0],
        item[1],
    ))
    return ranked


def choose(cases, trials, budget, strategy, weight, abstention="always"):
    return {case_id for _, case_id in ranking(cases, trials, strategy, weight, abstention)[:budget]}


def row_quality(row):
    if row["outcome"] not in {"success", "fallback_answered", "policy_redirected"}:
        return 0, 0.0
    return int(row.get("exact_match", False)), row.get("f1", 0.0)


def p95(values):
    values = sorted(value for value in values if value is not None)
    return values[(95 * len(values) + 99) // 100 - 1] if values else None


def evaluate(cases, trials, selected, cascade=False):
    exact, f1, first, total = 0, 0.0, [], []
    by_scenario = {}
    for case_id, case in cases.items():
        modes = trials[case_id]
        local = modes["local"]
        picked = modes["cloud"] if case_id in selected else local
        # A failed second attempt leaves the completed local answer available.
        if cascade and picked["outcome"] == "failed":
            picked = local
        match, overlap = row_quality(picked)
        exact += match
        f1 += overlap
        elapsed_local = local["total_ms"] if case_id in selected and cascade else 0
        first_ms = picked.get("first_text_ms")
        elapsed_total = picked["total_ms"]
        if cascade and case_id in selected and picked is local:
            elapsed_local = modes["cloud"]["total_ms"]
            first_ms = local["total_ms"]
        first.append(elapsed_local + first_ms if first_ms is not None else None)
        total.append(elapsed_local + elapsed_total)
        scenario = case.get("scenario", "extractive")
        counts = by_scenario.setdefault(scenario, Counter())
        counts.update({"cases": 1, "exact": match, "second_calls": int(case_id in selected)})
        if scenario == "extractive":
            _, margin = features(case)
            if case["slice"] == "short" and margin < 0.10:
                diagnostic = by_scenario.setdefault("short_weak_evidence", Counter())
                diagnostic.update({"cases": 1, "exact": match, "second_calls": int(case_id in selected)})
            elif case["slice"] == "long" and margin >= 0.25:
                diagnostic = by_scenario.setdefault("long_clear_evidence", Counter())
                diagnostic.update({"cases": 1, "exact": match, "second_calls": int(case_id in selected)})
    return {
        "cases": len(cases), "exact": exact, "mean_f1": f1 / len(cases),
        "second_calls": len(selected), "estimated_first_text_p95_ms": p95(first),
        "estimated_total_p95_ms": p95(total), "first_text_samples": sum(x is not None for x in first),
        "scenarios": by_scenario,
    }


def release_inputs(args, split):
    fixture_bytes = getattr(args, f"{split}_fixture").read_bytes()
    report_bytes = getattr(args, f"{split}_report").read_bytes()
    fixture, report = json.loads(fixture_bytes), json.loads(report_bytes)
    cases, trials = paired(fixture_bytes, fixture, report, split)
    return fixture, report, cases, trials, hashlib.sha256(report_bytes).hexdigest()


def freeze(args):
    fixture, report, cases, trials, digest = release_inputs(args, "development")
    budget = round(len(cases) * args.second_share)
    result = {}
    for strategy in ("evidence", "cascade"):
        candidates = []
        abstentions = ("always", "when_evidence_exists", "never") if strategy == "cascade" else ("always",)
        for abstention in abstentions:
            for weight in WEIGHTS:
                selected = choose(cases, trials, budget, strategy, weight, abstention)
                scores = evaluate(cases, trials, selected, cascade=strategy == "cascade")
                candidates.append({"weight": weight, "abstention": abstention, **scores})
        chosen = max(candidates, key=lambda row: (row["exact"], -row["second_calls"], row["mean_f1"]))
        ranked = ranking(cases, trials, strategy, chosen["weight"], chosen["abstention"])
        if budget and ranked:
            chosen["threshold"] = ranked[min(len(ranked), budget) - 1][0]
        else:
            chosen["threshold"] = None
        result[strategy] = chosen
    return {
        "second_share": args.second_share, "development_report_sha256": digest,
        "build": report["gateway_build"], "deployment": report["deployment"],
        "runner_source_sha256": report["runner_source_sha256"], "prompt": fixture["prompt"],
        "strategies": result,
        "development_titles": sorted({normalize(case["title"]) for case in cases.values()}),
        "development_passage_hashes": sorted(
            hashlib.sha256(block.encode()).hexdigest() for block in context_blocks(cases.values())
        ),
        "development_question_hashes": sorted(
            hashlib.sha256(normalize(case["question"]).encode()).hexdigest() for case in cases.values()
            if case.get("scenario") != "unanswerable"
        ),
    }


def validate(args):
    decision = json.loads(args.decision.read_bytes())
    fixture, report, cases, trials, digest = release_inputs(args, "heldout")
    if any((
        decision["build"] != report["gateway_build"],
        decision["deployment"] != report["deployment"],
        decision["runner_source_sha256"] != report["runner_source_sha256"],
        decision["prompt"] != fixture["prompt"],
        set(decision["development_titles"]) & {normalize(case["title"]) for case in cases.values()},
        set(decision["development_passage_hashes"])
        & {hashlib.sha256(block.encode()).hexdigest() for block in context_blocks(cases.values())},
        set(decision["development_question_hashes"]) & {
            hashlib.sha256(normalize(case["question"]).encode()).hexdigest() for case in cases.values()
            if case.get("scenario") != "unanswerable"
        },
    )):
        raise ValueError("heldout identity or separation check failed")
    prior_titles = {
        normalize(case["title"]) for path in args.exclude_prior_fixture
        for case in json.loads(path.read_bytes())["cases"]
    }
    excluded = len(cases)
    cases = {case_id: case for case_id, case in cases.items() if normalize(case["title"]) not in prior_titles}
    excluded -= len(cases)
    if not cases:
        raise ValueError("no heldout cases remain after excluding prior articles")
    trials = {case_id: trials[case_id] for case_id in cases}
    allowed = {c for c in cases if eligible(cases[c], trials[c])}
    budget = min(round(len(cases) * decision["second_share"]), len(allowed))
    result = {}
    for strategy in ("length", "evidence", "cascade"):
        profile = decision["strategies"].get(strategy, {})
        weight = profile.get("weight", 0.0)
        abstention = profile.get("abstention", "always")
        selected = choose(cases, trials, budget, strategy, weight, abstention)
        random_ids = set(random.Random(2028).sample(sorted(allowed), len(selected)))
        local_matches = sum(row_quality(modes["local"])[0] for modes in trials.values())
        eligible_gain = sum(
            row_quality(trials[c]["cloud"])[0] - row_quality(trials[c]["local"])[0]
            for c in allowed
        )
        result[strategy] = {
            **evaluate(cases, trials, selected, cascade=strategy == "cascade"),
            "same_call_length": evaluate(cases, trials, choose(cases, trials, len(selected), "length", 0)),
            "same_call_random": evaluate(cases, trials, random_ids),
            "same_call_random_expected_exact": local_matches + (
                eligible_gain * len(selected) / len(allowed) if allowed else 0
            ),
        }
        if strategy in decision["strategies"]:
            threshold = decision["strategies"][strategy]["threshold"]
            threshold_ids = {c for score, c in ranking(cases, trials, strategy, weight, abstention)
                             if threshold is not None and score >= threshold}
            result[strategy]["fixed_development_threshold"] = evaluate(
                cases, trials, threshold_ids, cascade=strategy == "cascade"
            )
        same_call_length = choose(cases, trials, len(selected), "length", 0)
        result[strategy]["exact_delta_vs_same_call_length"] = paired_interval(
            cases, trials, selected, same_call_length, cascade=strategy == "cascade"
        )
        if strategy == "cascade":
            result[strategy]["shadow_reasons"] = Counter(
                escalation_reason(trials[c]["local"]) or "verbatim" for c in allowed
            )
    result["local"] = evaluate(cases, trials, set())
    result["second_where_eligible"] = evaluate(cases, trials, allowed)
    auto = {row["case"]: row for row in report["requests"] if row["mode"] == "auto" and row["case"] in cases}
    if set(auto) != set(cases):
        raise ValueError("each case needs an observed Auto response")
    result["observed_auto"] = {
        "cases": len(cases), "exact": sum(row_quality(row)[0] for row in auto.values()),
        "mean_f1": sum(row_quality(row)[1] for row in auto.values()) / len(cases),
        "second_calls": sum(row.get("initial_provider") == "cloud" for row in auto.values()),
        "first_text_p95_ms": p95(row.get("first_text_ms") for row in auto.values()),
        "total_p95_ms": p95(row["total_ms"] for row in auto.values()),
    }
    discordance = {}
    for case_id, case in cases.items():
        modes = trials[case_id]
        if case.get("scenario") == "extractive" and eligible(case, modes):
            label = (row_quality(modes["local"])[0], row_quality(modes["cloud"])[0])
            counts = discordance.setdefault(case["slice"], Counter())
            counts[{(0, 0): "neither", (0, 1): "second_only", (1, 0): "local_only", (1, 1): "both"}[label]] += 1
    return {"heldout_report_sha256": digest, "budget": budget, "eligible": len(allowed),
            "excluded_prior_article_cases": excluded,
            "policy_disallowed": sum(modes["cloud"]["outcome"] in POLICY for modes in trials.values()),
            "extractive_discordance_by_slice": discordance, "results": result}


def paired_interval(cases, trials, selected, baseline, *, cascade):
    clusters = {}
    for case_id, case in sorted(cases.items()):
        modes = trials[case_id]
        row = modes["cloud"] if case_id in selected else modes["local"]
        if cascade and row["outcome"] == "failed":
            row = modes["local"]
        reference = modes["cloud"] if case_id in baseline else modes["local"]
        clusters.setdefault(case["title"], []).append(row_quality(row)[0] - row_quality(reference)[0])
    groups = [clusters[title] for title in sorted(clusters)]
    totals = [(sum(group), len(group)) for group in groups]
    rng = random.Random(2028)
    distribution = []
    for _ in range(2000):
        sample = rng.choices(totals, k=len(totals))
        distribution.append(sum(total for total, _ in sample) / sum(size for _, size in sample))
    distribution.sort()
    return {
        "delta": sum(total for total, _ in totals) / len(cases),
        "articles": len(totals), "lower_95": distribution[50], "upper_95": distribution[1949],
    }


def live_cascade(args):
    decision = json.loads(args.decision.read_bytes())
    fixture = json.loads(args.heldout_fixture.read_bytes())
    if fixture["split"] != "heldout" or fixture["prompt"] != decision["prompt"]:
        raise ValueError("live cascade requires the frozen heldout prompt")
    profile = decision["strategies"]["cascade"]
    cases = fixture["cases"]
    picked = sorted(cases, key=lambda case: hashlib.sha256(case["id"].encode()).digest())[:args.limit]
    counts, timings = Counter(), []
    budget = int(len(picked) * decision["second_share"])
    for case in picked:
        local = request_case(args.url, "local", case, 0, fixture["prompt"], kind="qa")
        rule = local.get("rule") or ""
        mode_rows = {"local": local, "cloud": {"outcome": "unobserved"}}
        escalation = (
            counts["second_requests"] < budget and profile["threshold"] is not None
            and priority(case, profile["weight"]) >= profile["threshold"]
            and should_retry(case, local, profile.get("abstention", "always"))
            and not rule.startswith(("privacy.", "guard."))
            and eligible(case, mode_rows)
        )
        elapsed = local["total_ms"]
        answer = local
        if escalation:
            counts["second_requests"] += 1
            second = request_case(args.url, "cloud", case, 0, fixture["prompt"], kind="qa")
            elapsed += second["total_ms"]
            counts[f"second_{second['outcome']}"] += 1
            if second["outcome"] == "success" and second.get("provider") == "cloud":
                answer = second
        counts["cases"] += 1
        counts["local_exact"] += row_quality(local)[0]
        counts["cascade_exact"] += row_quality(answer)[0]
        timings.append(elapsed)
    return {"counts": counts, "request_limit": budget, "live_total_p95_ms": p95(timings)}


def diagnose_corrections(args):
    fixture = json.loads(args.heldout_fixture.read_bytes())
    report = json.loads(args.heldout_report.read_bytes())
    if fixture["split"] != "heldout" or report["dataset_sha256"] != hashlib.sha256(
        args.heldout_fixture.read_bytes()
    ).hexdigest():
        raise ValueError("correction diagnosis requires the measured heldout fixture")
    originals = {row["case"]: row for row in report["requests"] if row["mode"] == "local"}
    prompt = "這一則已更正前文。請以這一則的段落與問題為準，並回答這一則的問題。\n" + fixture["prompt"]
    counts = Counter()
    timings = []
    for case in fixture["cases"]:
        if case.get("scenario") != "correction":
            continue
        observed = request_case(args.url, "local", case, 0, prompt, kind="qa")
        # The final user correction and the current passage are consecutive turns.
        # Re-send them together to distinguish prompt adherence from turn formatting.
        history = case["history"]
        joined = {**case, "history": history[:-1]}
        joined_prompt = history[-1]["content"] + "\n" + fixture["prompt"]
        consolidated = request_case(args.url, "local", joined, 0, joined_prompt, kind="qa")
        counts["cases"] += 1
        counts["original_exact"] += row_quality(originals[case["id"]])[0]
        counts["explicit_latest_turn_exact"] += row_quality(observed)[0]
        counts["combined_user_turn_exact"] += row_quality(consolidated)[0]
        timings.append(observed["total_ms"])
    return {"counts": counts, "total_p95_ms": p95(timings), "scope": "post-hoc local prompt diagnosis"}


def native_runtime(args):
    fixture, report, cases, trials, digest = release_inputs(args, "heldout")
    outcomes = {}
    cloud_attempts = set()
    cloud_final = set()
    for case_id, case in cases.items():
        observed = request_case(args.url, "auto", case, 0, fixture["prompt"], kind="qa")
        outcomes[case_id] = observed
        probe = observed.get("grounded_qa_probe", {})
        if probe.get("escalation_attempted"):
            cloud_attempts.add(case_id)
        if observed.get("provider") == "cloud":
            cloud_final.add(case_id)
    policy_blocked = {case_id for case_id, modes in trials.items() if modes["cloud"]["outcome"] in POLICY}
    direct = choose(cases, trials, len(cloud_attempts), "length", 0)
    baseline = {
        row["case"]: row for row in report["requests"]
        if row["mode"] == "auto" and row["case"] in cases
    }
    return {
        "gateway_build": args.gateway_build, "baseline_report_sha256": digest, "cases": len(cases),
        "exact": sum(row_quality(row)[0] for row in outcomes.values()),
        "lenient": sum(bool(row_quality(row)[0] or row.get("lenient_match")) for row in outcomes.values()),
        "mean_f1": sum(row_quality(row)[1] for row in outcomes.values()) / len(cases),
        "local_baseline_exact": sum(row_quality(modes["local"])[0] for modes in trials.values()),
        "prior_auto_exact": sum(row_quality(row)[0] for row in baseline.values()),
        "prior_auto_second": sum(row.get("provider") == "cloud" for row in baseline.values()),
        "same_attempt_length_replay": evaluate(cases, trials, direct),
        "cloud_attempts": len(cloud_attempts), "cloud_final": len(cloud_final),
        "policy_blocked": len(policy_blocked),
        "policy_errors": sorted(policy_blocked & cloud_attempts),
        "timeout_count": sum(row.get("grounded_qa_probe", {}).get("escalation_timed_out", False)
                             for row in outcomes.values()),
        "outcomes": Counter(row["outcome"] for row in outcomes.values()),
        "total_p95_ms": p95(row["total_ms"] for row in outcomes.values()),
        "first_text_p95_ms": p95(row.get("first_text_ms") for row in outcomes.values()),
        "rows": list(outcomes.values()),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    for name, split in (("freeze", "development"), ("validate", "heldout")):
        sub = commands.add_parser(name)
        sub.add_argument(f"--{split}-fixture", type=Path, required=True)
        sub.add_argument(f"--{split}-report", type=Path, required=True)
        sub.add_argument("--output", type=Path, required=True)
        if name == "freeze":
            sub.add_argument("--second-share", type=float, default=0.50)
        else:
            sub.add_argument("--decision", type=Path, required=True)
            sub.add_argument("--exclude-prior-fixture", type=Path, action="append", default=[])
    live = commands.add_parser("live-cascade")
    live.add_argument("--decision", type=Path, required=True)
    live.add_argument("--heldout-fixture", type=Path, required=True)
    live.add_argument("--limit", type=int, default=36)
    live.add_argument("--url", required=True)
    live.add_argument("--output", type=Path, required=True)
    corrections = commands.add_parser("diagnose-corrections")
    corrections.add_argument("--heldout-fixture", type=Path, required=True)
    corrections.add_argument("--heldout-report", type=Path, required=True)
    corrections.add_argument("--url", required=True)
    corrections.add_argument("--output", type=Path, required=True)
    runtime = commands.add_parser("native-runtime")
    runtime.add_argument("--heldout-fixture", type=Path, required=True)
    runtime.add_argument("--heldout-report", type=Path, required=True)
    runtime.add_argument("--url", required=True)
    runtime.add_argument("--gateway-build", required=True)
    runtime.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.command == "freeze" and not 0 <= args.second_share <= 1:
        parser.error("second share must lie between zero and one")
    if args.command == "live-cascade" and args.limit < 1:
        parser.error("live limit must be positive")
    result = {
        "freeze": freeze, "validate": validate, "live-cascade": live_cascade,
        "diagnose-corrections": diagnose_corrections,
        "native-runtime": native_runtime,
    }[args.command](args)
    with args.output.open("x", encoding="utf-8") as output:
        json.dump(result, output, ensure_ascii=False, indent=2)


if __name__ == "__main__":
    main()
