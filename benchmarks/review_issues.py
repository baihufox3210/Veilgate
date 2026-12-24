#!/usr/bin/env python3
"""Apply blinded issue verdicts as a separate score for a strict benchmark report."""

import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path


VERDICTS = {"equivalent", "different", "uncertain"}


def digest(data):
    return hashlib.sha256(data).hexdigest()


def candidate_id(case_id, issue):
    encoded = json.dumps([case_id, issue], ensure_ascii=False).encode()
    return digest(encoded)


def make_packet(rows, cases):
    """Move candidate text out of the scored rows and deduplicate by case and answer."""
    cases_by_id = {case["id"]: case for case in cases}
    candidates = {}
    for row in rows:
        issue = row.pop("_review_issue", None)
        if issue is None:
            continue
        case = cases_by_id[row["case"]]
        review_id = candidate_id(case["id"], issue)
        row["issue_review_id"] = review_id
        if review_id not in candidates:
            candidates[review_id] = {
                "id": review_id,
                "case": case["id"],
                "messages": case["messages"] if "messages" in case else [
                    {"role": "user", "content": case["ticket"]},
                ],
                "expected_issue": case["expected"]["issue"],
                "candidate_issue": issue,
            }
    return [candidates[key] for key in sorted(candidates)]


def score_review(report_bytes, packet, review):
    if packet["report_sha256"] != digest(report_bytes):
        raise ValueError("review packet belongs to a different benchmark report")
    report = json.loads(report_bytes)
    rows = report["requests"]
    expected_ids = {row["issue_review_id"] for row in rows if "issue_review_id" in row}
    packet_ids = set()
    for item in packet["candidates"]:
        if item["id"] != candidate_id(item["case"], item["candidate_issue"]) or item["id"] in packet_ids:
            raise ValueError("invalid or duplicate candidate ID in review packet")
        packet_ids.add(item["id"])
    if packet_ids != expected_ids:
        raise ValueError("review packet must contain exactly the candidates referenced by the report")
    verdicts = read_verdicts(packet, review)

    common = {(trial["case"], trial["repeat"]) for trial in report["summary"]["paired_trials"]}
    groups = {}
    for mode in report["summary"]["groups"]:
        group = [row for row in rows if row["mode"] == mode]
        groups[mode] = {
            "all": summarize(group, verdicts),
            "paired": summarize([row for row in group if (row["case"], row["repeat"]) in common], verdicts),
        }
    return {
        "dataset": report["dataset"], "report_sha256": packet["report_sha256"],
        "reviewer": review["reviewer"], "distinct_candidates": len(packet_ids),
        "verdicts_by_candidate": dict(Counter(verdicts.values())), "groups": groups,
        "paired_local_vs_cloud": compare_paired_routes(rows, common, verdicts),
    }


def read_verdicts(packet, review):
    if review["packet_sha256"] != digest(encode(packet)):
        raise ValueError("verdicts belong to a different review packet")
    reviewer = review["reviewer"]
    if not isinstance(reviewer, str) or not reviewer.strip():
        raise ValueError("reviewer is required")
    verdicts = {}
    for label in review["verdicts"]:
        review_id, verdict, note = label["id"], label["verdict"], label["reason"]
        if review_id in verdicts or verdict not in VERDICTS or not isinstance(note, str) or not note.strip():
            raise ValueError(f"invalid or duplicate verdict for {review_id}")
        verdicts[review_id] = verdict
    if set(verdicts) != {item["id"] for item in packet["candidates"]}:
        raise ValueError("supply exactly one verdict for each candidate, using uncertain where needed")
    return verdicts


def calibration_packet(fixture):
    expected = {}
    candidates = []
    for item in fixture["cases"]:
        key = candidate_id(item["case"], item["candidate_issue"])
        verdict = item["expected_verdict"]
        if key in expected or verdict not in VERDICTS:
            raise ValueError("invalid or duplicate calibration candidate")
        expected[key] = verdict
        candidates.append({
            "id": key,
            **{field: item[field] for field in ("case", "messages", "expected_issue", "candidate_issue")},
        })
    if set(expected.values()) != VERDICTS:
        raise ValueError("calibration must include positives, negatives, and uncertain cases")
    return {"candidates": sorted(candidates, key=lambda item: item["id"])}, expected


def score_calibration(fixture, review):
    packet, expected = calibration_packet(fixture)
    verdicts = read_verdicts(packet, review)
    counts = Counter((label, verdicts[key]) for key, label in expected.items())
    return {
        "dataset": fixture["name"],
        "reviewer": review["reviewer"],
        "confusion": {
            label: {prediction: counts[label, prediction] for prediction in sorted(VERDICTS)}
            for label in sorted(VERDICTS)
        },
        "equivalent_recall": counts["equivalent", "equivalent"] / sum(label == "equivalent" for label in expected.values()),
        "false_acceptance_rate": (
            (counts["different", "equivalent"] + counts["uncertain", "equivalent"])
            / sum(label != "equivalent" for label in expected.values())
        ),
    }


def summarize(rows, verdicts):
    reviewed = Counter()
    strict_issue = strict_usable = rescued = 0
    for row in rows:
        fields = row.get("field_matches") or {}
        strict_issue += bool(fields.get("issue"))
        strict_usable += bool(row.get("usable_summary"))
        review_id = row.get("issue_review_id")
        if review_id is not None:
            verdict = verdicts[review_id]
            reviewed[verdict] += 1
            if review_rescues(row, verdicts):
                rescued += 1
    return {
        "requests": len(rows), "reviewed_responses": dict(reviewed),
        "strict_issue_matches": strict_issue,
        "issue_matches_with_review": strict_issue + reviewed["equivalent"],
        "strict_usable_summaries": strict_usable, "rescued_summaries": rescued,
        "usable_summaries_with_review": strict_usable + rescued,
        "usable_summary_rate_with_review": (strict_usable + rescued) / len(rows) if rows else None,
    }


def review_rescues(row, verdicts):
    fields = row.get("field_matches") or {}
    return verdicts.get(row.get("issue_review_id")) == "equivalent" and all(
        fields.get(field) for field in ("ticket", "state", "next_action")
    )


def compare_paired_routes(rows, common, verdicts):
    paired = {
        ((row["case"], row["repeat"]), row["mode"]): row for row in rows
        if (row["case"], row["repeat"]) in common
    }
    labels = {(True, True): "both_usable", (True, False): "local_only",
              (False, True): "cloud_only", (False, False): "neither_usable"}
    counts = {name: Counter() for name in ("strict", "with_review")}
    for trial in common:
        local, cloud = (paired[trial, mode] for mode in ("local", "cloud"))
        strict = (bool(local.get("usable_summary")), bool(cloud.get("usable_summary")))
        reviewed = (strict[0] or review_rescues(local, verdicts), strict[1] or review_rescues(cloud, verdicts))
        counts["strict"][labels[strict]] += 1
        counts["with_review"][labels[reviewed]] += 1
    return {name: {label: count[label] for label in labels.values()} for name, count in counts.items()}


def encode(payload):
    return (json.dumps(payload, ensure_ascii=False, indent=2) + "\n").encode()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--report", type=Path)
    source.add_argument("--calibration", type=Path)
    parser.add_argument("--packet", type=Path, required=True)
    parser.add_argument("--verdicts", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    inputs = [args.report or args.calibration, args.packet]
    if args.verdicts:
        inputs.append(args.verdicts)
    if args.output.resolve() in {path.resolve() for path in inputs}:
        parser.error("output must differ from all inputs")
    try:
        if args.calibration:
            fixture = json.loads(args.calibration.read_bytes())
            packet = calibration_packet(fixture)[0]
            if not args.verdicts and not args.packet.exists():
                args.packet.write_bytes(encode(packet))
            if json.loads(args.packet.read_bytes()) != packet:
                raise ValueError("review packet belongs to a different calibration fixture")
        else:
            packet = json.loads(args.packet.read_bytes())
            report_bytes = args.report.read_bytes()
            if packet["report_sha256"] != digest(report_bytes):
                raise ValueError("review packet belongs to a different benchmark report")
        if args.verdicts:
            review = json.loads(args.verdicts.read_bytes())
            result = score_calibration(fixture, review) if args.calibration else score_review(report_bytes, packet, review)
        else:
            result = {
                "packet_sha256": digest(encode(packet)), "reviewer": "",
                "verdicts": [{"id": item["id"], "verdict": "", "reason": ""} for item in packet["candidates"]],
            }
        args.output.write_bytes(encode(result))
    except (KeyError, OSError, TypeError, ValueError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
