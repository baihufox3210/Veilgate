#!/usr/bin/env python3
"""Freeze a per-slice local/second-model QA routing decision offline and validate it on heldout data."""

import argparse
import hashlib
import json
import math
from pathlib import Path
import random

from prepare_drcd import context_blocks, normalize

SLICES = ("short", "long")
SIDES = ("local", "cloud")
POLICY = {"policy_denied", "policy_redirected"}
RULE = {
    "min_complete_trials": 25,
    "min_cloud_exact": 0.80,
    "min_exact_improvement": 0.10,
    "max_cloud_first_text_p95_ms": 2000,
}
CONCLUSION = {"min_lower_vs_local_exclusive": 0.0, "min_lower_vs_second": -0.05, "max_first_text_p95_ms": 2000}
BUDGET_RULE = {"target_second_share": 0.50, "max_heldout_second_share": 0.55,
               "min_second_f1": 0.75, "min_second_exact": 0.60}
BOOTSTRAP = {"resamples": 2000, "seed": 2026, "cluster": "normalized title"}


def sha(data):
    return hashlib.sha256(data).hexdigest()


def load(path):
    data = path.read_bytes()
    return data, json.loads(data)


def correct(row):
    return row["outcome"] == "success" and bool(row.get("exact_match"))


def f1(row):
    return row.get("f1", 0.0) if row["outcome"] == "success" else 0.0


def p95(rows):
    values = sorted(
        row["first_text_ms"] if row["outcome"] == "success" and row.get("first_text_ms") is not None
        else math.inf for row in rows
    )
    if not values:
        return None
    value = values[math.ceil(len(values) * .95) - 1]
    return None if math.isinf(value) else value


def latency(rows):
    values = sorted(row["first_text_ms"] for row in rows
                    if row["outcome"] == "success" and row.get("first_text_ms") is not None)
    return {
        "count": len(rows),
        "missing_or_failed": len(rows) - len(values),
        "p50": values[math.ceil(len(values) * .5) - 1] if values else None,
        "p95_failures_as_infinite": p95(rows),
    }


def paired(fixture_bytes, fixture, report, split):
    if fixture.get("kind") != "qa" or fixture.get("split") != split:
        raise ValueError(f"fixture must be a {split} QA fixture")
    if report.get("fixture_kind") != "qa" or report.get("dataset_split") != split:
        raise ValueError(f"report must be a {split} QA report")
    if report.get("dataset_sha256") != sha(fixture_bytes):
        raise ValueError("report was not produced from this fixture")
    if report.get("repeats_per_mode_and_case") != 1:
        raise ValueError("exactly one repeat is supported")
    cases = {case["id"]: case for case in fixture["cases"]}
    if not cases or len(cases) != len(fixture["cases"]):
        raise ValueError("fixture needs distinct case IDs")
    trials = {}
    for row in report["requests"]:
        if row["mode"] not in SIDES:
            continue
        if row["case"] not in cases or row["repeat"] != 0:
            raise ValueError(f"unexpected request {row['case']} repeat {row['repeat']}")
        if row["mode"] in trials.setdefault(row["case"], {}):
            raise ValueError(f"{row['case']}: duplicate {row['mode']} request")
        trials[row["case"]][row["mode"]] = row
    if set(trials) != set(cases) or any(set(modes) != set(SIDES) for modes in trials.values()):
        raise ValueError("every fixture case needs exactly one forced local and one forced cloud request")
    for case_id, modes in trials.items():
        for row in modes.values():
            if row.get("slice") not in SLICES or row["slice"] != cases[case_id]["slice"]:
                raise ValueError(f"{case_id}: report slice differs from fixture")
            if row["outcome"] == "success" and (
                row.get("provider") != row["mode"] or type(row.get("exact_match")) is not bool
            ):
                raise ValueError(f"{case_id}: successful forced route needs the requested provider and a score")
    return cases, trials


def models(trials):
    seen = {side: sorted({
        f"{modes[side].get('provider_name')}/{modes[side].get('model')}"
        for modes in trials.values()
        if modes[side]["outcome"] == "success" and modes[side].get("provider") == side
    }) for side in SIDES}
    if any(len(names) != 1 for names in seen.values()):
        raise ValueError(f"expected one model per forced side, saw {seen}")
    return {side: names[0] for side, names in seen.items()}


def identity(fixture, report):
    config = report.get("gateway_config") or {}
    return {
        "deployment": report.get("deployment"),
        "gateway_build": report.get("gateway_build"),
        "prompt_sha256": sha(fixture["prompt"].encode()),
        "compare_runner_source_sha256": report.get("runner_source_sha256"),
        "warmup_per_mode_and_case": report.get("warmup_per_mode_and_case"),
        "gateway_policy": {key: config.get(key) for key in ("never_cloud", "redact_local", "restore_redacted")},
        "routing_source_sha256": sha(Path(__file__).read_bytes()),
        "source_url": fixture["provenance"].get("source_url"),
        "source_revision": fixture["provenance"].get("source_revision"),
        "allowlist_sha256": fixture["provenance"].get("allowlist_sha256"),
        "seed": fixture["provenance"].get("seed"),
        "long_context_chars": fixture["provenance"].get("long_context_chars"),
        "fixture_builder": fixture["provenance"].get("builder"),
    }


def freeze_slice(rows, budgeted=False):
    complete = [modes for modes in rows if all(modes[side]["outcome"] == "success" for side in SIDES)]
    disallowed = sum(modes["cloud"]["outcome"] in POLICY for modes in rows)
    local_wins = sum(correct(modes["local"]) for modes in rows)
    cloud_wins = sum(correct(modes["cloud"]) for modes in rows)
    local = local_wins / len(rows) if rows else 0.0
    cloud = cloud_wins / len(rows) if rows else 0.0
    improvement = (cloud_wins - local_wins) / len(rows) if rows else 0.0
    cloud_f1 = math.fsum(f1(modes["cloud"]) for modes in rows) / len(rows) if rows else 0.0
    eligible = [modes["cloud"] for modes in rows if modes["cloud"]["outcome"] not in POLICY]
    cloud_p95 = p95(eligible)
    checks = {
        "complete_trials": len(complete) >= RULE["min_complete_trials"],
        "local_below_quality_target": local < RULE["min_cloud_exact"],
        "cloud_exact": cloud >= (BUDGET_RULE["min_second_exact"] if budgeted else RULE["min_cloud_exact"]),
        "exact_improvement": improvement >= RULE["min_exact_improvement"],
        "cloud_first_text_p95": cloud_p95 is not None and cloud_p95 <= RULE["max_cloud_first_text_p95_ms"],
    }
    if budgeted:
        checks["cloud_f1"] = cloud_f1 >= BUDGET_RULE["min_second_f1"]
    return {
        "selected": "cloud" if all(checks.values()) else "local",
        "checks": checks,
        "samples": len(rows),
        "complete_trials": len(complete),
        "policy_disallowed_cloud": disallowed,
        "local_exact_full": local,
        "cloud_exact_full": cloud,
        "cloud_f1_full": cloud_f1,
        "exact_improvement_full": improvement,
        "cloud_first_text_p95_ms": cloud_p95,
        "clean_pair_diagnostics": {
            "pairs": len(complete),
            "local_exact": sum(correct(m["local"]) for m in complete) / len(complete) if complete else None,
            "cloud_exact": sum(correct(m["cloud"]) for m in complete) / len(complete) if complete else None,
        },
    }


def freeze(args):
    fixture_bytes, fixture = load(args.fixture)
    report_bytes, report = load(args.report)
    cases, trials = paired(fixture_bytes, fixture, report, "development")
    slices = {
        name: freeze_slice([trials[c] for c in sorted(cases) if cases[c]["slice"] == name], args.budgeted)
        for name in SLICES
    }
    mapping = {name: slices[name]["selected"] for name in SLICES}
    if args.budgeted:
        eligible = [name for name in SLICES if mapping[name] == "cloud"
                    and slices[name]["samples"] / len(cases) <= BUDGET_RULE["target_second_share"]]
        chosen = max(eligible, key=lambda name: slices[name]["exact_improvement_full"], default=None)
        mapping = {name: "cloud" if name == chosen else "local" for name in SLICES}
    decision = {
        "rule": RULE,
        "mapping": mapping,
        "budget_rule": BUDGET_RULE if args.budgeted else None,
        "development": slices,
        "identity": identity(fixture, report),
        "models": models(trials),
        "development_fixture_sha256": sha(fixture_bytes),
        "development_report_sha256": sha(report_bytes),
        "development_runner_commit": report.get("runner_commit"),
        "development_source_sha256": fixture["provenance"].get("source_sha256"),
        "development_counterpart_sha256": fixture["provenance"].get("counterpart_sha256"),
        "development_titles": sorted({normalize(case["title"]) for case in cases.values()}),
        "development_source_ids": sorted({str(case["source_id"]) for case in cases.values()}),
        "development_case_ids": sorted(cases),
        "development_question_hashes": sorted({sha(normalize(case["question"]).encode()) for case in cases.values()}),
        "development_passage_hashes": sorted({sha(block.encode()) for block in context_blocks(cases.values())}),
    }
    if args.second_generation_cost is not None:
        decision["measured_auto"] = measured_qa(slices, trials, decision["models"]["cloud"],
                                               args.second_generation_cost, mapping, args.budgeted)
    return decision


def grounded_context_length(row):
    classification = row.get("classification") or {}
    if (
        classification.get("intent") == "grounded_qa"
        and classification.get("intent_source") == "rules"
        and classification.get("context") == "standalone"
        and classification.get("disposition") == "ready"
        and not any(classification.get(key) for key in ("requirements", "secondary_intents", "operation"))
    ):
        return classification.get("context_chars")
    return None


def measured_qa(slices, trials, model_name, generation_cost, mapping, budgeted):
    provider, model = model_name.split("/", 1)
    profiles = []
    for name, stats in slices.items():
        if mapping[name] != "cloud":
            continue
        rows = [modes["cloud"] for modes in trials.values() if modes["cloud"]["slice"] == name]
        lengths = [
            grounded_context_length(row) for row in rows
            if row["outcome"] not in POLICY
        ]
        if not lengths or any(not isinstance(length, int) or length < 1 for length in lengths):
            continue
        profiles.append({
            "intent": "grounded_qa", "provider": provider, "model": model,
            "samples": stats["complete_trials"], "quality": stats["cloud_f1_full"] if budgeted else stats["cloud_exact_full"],
            "generation_cost_usd": generation_cost, "first_text_p95_ms": stats["cloud_first_text_p95_ms"],
            "min_context_chars": min(lengths), "max_context_chars": max(lengths),
        })
    return {
        "min_samples": RULE["min_complete_trials"],
        "min_quality": BUDGET_RULE["min_second_f1"] if budgeted else RULE["min_cloud_exact"],
        "max_first_text_p95_ms": RULE["max_cloud_first_text_p95_ms"], "profiles": profiles,
    }


def summary(chosen):
    return {
        "samples": len(chosen),
        "exact": sum(correct(row) for row in chosen) / len(chosen) if chosen else None,
        "f1": math.fsum(f1(row) for row in chosen) / len(chosen) if chosen else None,
        "outcomes": {o: sum(row["outcome"] == o for row in chosen) for o in sorted({r["outcome"] for r in chosen})},
        "latency_first_text_ms": latency(chosen),
    }


def bootstrap(ids, cases, routes, eligible=(), second_share=None):
    clusters = {}
    for case_id in ids:
        clusters.setdefault(normalize(cases[case_id]["title"]), []).append(case_id)
    titles = sorted(clusters)
    rng = random.Random(BOOTSTRAP["seed"])
    expected = {
        case_id: (
            correct(routes["local"][case_id])
            + (second_share or 0) * (correct(routes["cloud"][case_id]) - correct(routes["local"][case_id]))
            if case_id in eligible else correct(routes["local"][case_id])
        ) for case_id in ids
    }
    differences = {
        key: {c: correct(routes["candidate"][c]) - correct(routes[baseline][c]) for c in ids}
        for key, baseline in (("vs_local", "local"), ("vs_second", "cloud"))
    }
    if second_share is not None:
        differences["vs_same_budget_random"] = {c: correct(routes["candidate"][c]) - expected[c] for c in ids}
    deltas = {key: [] for key in differences}
    for _ in range(BOOTSTRAP["resamples"]):
        sample = [case_id for _ in titles for case_id in clusters[rng.choice(titles)]]
        for key, values in differences.items():
            deltas[key].append(math.fsum(values[c] for c in sample) / len(sample))
    result = {"clusters": len(titles), **BOOTSTRAP}
    for key, values in deltas.items():
        values.sort()
        point = math.fsum(differences[key].values()) / len(ids)
        result[key] = {
            "exact_delta": point,
            "ci95_lower": values[int(.025 * len(values))],
            "ci95_upper": values[min(len(values) - 1, int(.975 * len(values)))],
        }
    return result


def validate(args):
    decision_bytes, decision = load(args.decision)
    fixture_bytes, fixture = load(args.fixture)
    report_bytes, report = load(args.report)
    cases, trials = paired(fixture_bytes, fixture, report, "heldout")
    if decision["rule"] != RULE or set(decision["mapping"]) != set(SLICES) or (
        set(decision["mapping"].values()) - set(SIDES)
    ):
        raise ValueError("invalid frozen routing decision")
    budgeted = decision.get("budget_rule") is not None
    if budgeted and decision["budget_rule"] != BUDGET_RULE:
        raise ValueError("invalid frozen budget rule")
    if args.check_runtime and "measured_auto" not in decision:
        raise ValueError("runtime validation requires a measured configuration in the frozen decision")
    current = identity(fixture, report)
    mismatched = sorted(key for key, value in decision["identity"].items() if current.get(key) != value)
    if mismatched:
        raise ValueError(f"heldout identity differs from frozen decision: {', '.join(mismatched)}")
    if models(trials) != decision["models"]:
        raise ValueError("heldout provider models differ from frozen decision")
    provenance = fixture["provenance"]
    if (
        provenance.get("source_sha256") != decision["development_counterpart_sha256"]
        or provenance.get("counterpart_sha256") != decision["development_source_sha256"]
        or provenance.get("source_sha256") == decision["development_source_sha256"]
    ):
        raise ValueError("heldout fixture is not built from the development counterpart source")
    overlap = {
        "titles": set(decision["development_titles"]) & {normalize(case["title"]) for case in cases.values()},
        "source_ids": set(decision["development_source_ids"]) & {str(case["source_id"]) for case in cases.values()},
        "case_ids": set(decision["development_case_ids"]) & set(cases),
        "questions": set(decision["development_question_hashes"])
        & {sha(normalize(case["question"]).encode()) for case in cases.values()},
        "passages": set(decision["development_passage_hashes"])
        & {sha(block.encode()) for block in context_blocks(cases.values())},
    }
    if any(overlap.values()):
        raise ValueError(f"heldout overlaps development: {({k: sorted(v) for k, v in overlap.items() if v})}")
    ids = sorted(cases)
    routes = {"local": {}, "cloud": {}, "candidate": {}}
    disallowed = []
    for case_id in ids:
        modes = trials[case_id]
        routes["local"][case_id] = modes["local"]
        blocked = modes["cloud"]["outcome"] in POLICY
        if blocked:
            disallowed.append(case_id)
        measured = decision.get("measured_auto")
        length = grounded_context_length(modes["local"])
        eligible = (
            any(length is not None and p["min_context_chars"] <= length <= p["max_context_chars"]
                for p in measured["profiles"])
            if measured is not None else decision["mapping"][cases[case_id]["slice"]] == "cloud"
        )
        use_cloud = eligible and not blocked
        routes["cloud"][case_id] = modes["local"] if blocked else modes["cloud"]
        routes["candidate"][case_id] = modes["cloud"] if use_cloud else modes["local"]
    cloud_share = sum(routes["candidate"][c] is trials[c]["cloud"] for c in ids) / len(ids)
    groups = {
        name: {
            "overall": summary([routes[name][c] for c in ids]),
            "by_slice": {s: summary([routes[name][c] for c in ids if cases[c]["slice"] == s]) for s in SLICES},
        } for name in ("candidate", "local", "cloud")
    }
    complete = [c for c in ids if all(trials[c][side]["outcome"] == "success" for side in SIDES)]
    eligible_ids = set(ids) - set(disallowed)
    budget_fraction = min(1, cloud_share * len(ids) / len(eligible_ids)) if eligible_ids else 0
    ci = bootstrap(ids, cases, routes, eligible_ids, budget_fraction if budgeted else None)
    candidate_p95 = groups["candidate"]["overall"]["latency_first_text_ms"]["p95_failures_as_infinite"]
    checks = {
        "both_providers_selected": 0 < cloud_share < 1,
        "lower_ci_vs_local_positive": ci["vs_local"]["ci95_lower"] > CONCLUSION["min_lower_vs_local_exclusive"],
        "lower_ci_vs_second_ok": ci["vs_second"]["ci95_lower"] >= CONCLUSION["min_lower_vs_second"],
        "first_text_p95_ok": candidate_p95 is not None and candidate_p95 <= CONCLUSION["max_first_text_p95_ms"],
    }
    if budgeted:
        checks.pop("lower_ci_vs_second_ok")
        checks["second_share_within_budget"] = cloud_share <= BUDGET_RULE["max_heldout_second_share"]
        checks["same_budget_delta_positive"] = ci["vs_same_budget_random"]["exact_delta"] > 0
    result = {
        "decision_sha256": sha(decision_bytes),
        "heldout_fixture_sha256": sha(fixture_bytes),
        "heldout_report_sha256": sha(report_bytes),
        "heldout_runner_commit": report.get("runner_commit"),
        "mapping": decision["mapping"],
        "identity": current,
        "models": decision["models"],
        "sample_count": len(ids),
        "slice_counts": {s: sum(cases[c]["slice"] == s for c in ids) for s in SLICES},
        "simulated_route_share": {"cloud": cloud_share, "local": 1 - cloud_share},
        "policy_disallowed_samples": {"count": len(disallowed), "case_ids": disallowed},
        "denominator": "all heldout samples; failures are wrong; candidate and all-second routes use local when policy disallows cloud",
        "groups": groups,
        "paired_exact_ci": ci,
        "clean_pair_diagnostics": {
            "pairs": len(complete),
            **{name: sum(correct(routes[name][c]) for c in complete) / len(complete) if complete else None
               for name in ("candidate", "local", "cloud")},
        },
        "conclusion_rule": CONCLUSION,
        "conclusion_checks": checks,
        "conclusion": "two_way_routing_supported" if all(checks.values()) else "two_way_routing_not_supported",
    }
    if args.check_runtime:
        result["runtime_auto"] = check_runtime_auto(report, ids, cases, routes, trials, eligible_ids, budgeted)
    return result


def check_runtime_auto(report, ids, cases, routes, trials, eligible, budgeted):
    auto = {row["case"]: row for row in report["requests"] if row["mode"] == "auto"}
    if set(auto) != set(ids):
        raise ValueError("runtime check requires the Auto response for every case")
    mismatches, policy_errors = [], []
    for case_id in ids:
        expected_side = "cloud" if routes["candidate"][case_id] is trials[case_id]["cloud"] else "local"
        observed = auto[case_id]
        if observed.get("initial_provider") != expected_side:
            mismatches.append(case_id)
        if trials[case_id]["cloud"]["outcome"] in POLICY and observed.get("initial_provider") == "cloud":
            policy_errors.append(case_id)
    runtime = summary([auto[case_id] for case_id in ids])
    providers = {side: sum(row.get("provider") == side for row in auto.values()) for side in SIDES}
    second_attempts = sum(row.get("initial_provider") == "cloud" for row in auto.values())
    share = min(1, second_attempts / len(eligible)) if eligible else 0
    ci = bootstrap(ids, cases, {**routes, "candidate": auto}, eligible, share if budgeted else None)
    latency_p95 = runtime["latency_first_text_ms"]["p95_failures_as_infinite"]
    checks = {
        "expected_initial_routes": not mismatches,
        "policy_respected": not policy_errors,
        "both_providers_responded": all(providers.values()),
        "lower_ci_vs_local_positive": ci["vs_local"]["ci95_lower"] > CONCLUSION["min_lower_vs_local_exclusive"],
        "lower_ci_vs_second_ok": ci["vs_second"]["ci95_lower"] >= CONCLUSION["min_lower_vs_second"],
        "first_text_p95_ok": latency_p95 is not None and latency_p95 <= CONCLUSION["max_first_text_p95_ms"],
    }
    if budgeted:
        checks.pop("lower_ci_vs_second_ok")
        checks["second_share_within_budget"] = second_attempts / len(ids) <= BUDGET_RULE["max_heldout_second_share"]
        checks["same_budget_delta_positive"] = ci["vs_same_budget_random"]["exact_delta"] > 0
    return {
        "passed": all(checks.values()), "checks": checks, "providers": providers, "quality": runtime,
        "paired_exact_ci": ci, "initial_route_mismatches": mismatches, "policy_errors": policy_errors,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    for name in ("freeze", "validate"):
        command = commands.add_parser(name)
        if name == "validate":
            command.add_argument("--decision", type=Path, required=True)
            command.add_argument("--check-runtime", action="store_true",
                                 help="Verify the heldout Auto outcomes against the measured policy")
        else:
            command.add_argument("--budgeted", action="store_true",
                                 help="Calibrate a 50%% second-model budget across the two QA slices")
            command.add_argument("--second-generation-cost", type=float,
                                 help="Measured cost per second-model generation for an opt-in grounded QA config")
        command.add_argument("--fixture", type=Path, required=True)
        command.add_argument("--report", type=Path, required=True)
        command.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if args.command == "freeze" and args.second_generation_cost is not None and (
        not math.isfinite(args.second_generation_cost) or args.second_generation_cost < 0
    ):
        parser.error("second generation cost must be finite and nonnegative")
    inputs = [args.fixture, args.report] + ([args.decision] if args.command == "validate" else [])
    if args.output.resolve() in {path.resolve() for path in inputs}:
        parser.error("output must differ from inputs")
    try:
        result = freeze(args) if args.command == "freeze" else validate(args)
    except (KeyError, OSError, TypeError, ValueError) as error:
        parser.error(str(error))
    with args.output.open("x") as output:
        output.write(json.dumps(result, ensure_ascii=False, indent=2) + "\n")
    print(json.dumps(result["mapping"]) if args.command == "freeze" else result["conclusion"])
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
