import io
import json
from pathlib import Path
import unittest
from unittest.mock import patch

from compare import FIELDS, MODES, case_messages, measured_profiles, request_case, score_answer, summarize, validate_cases


EXPECTED = {
    "ticket": "VG-1",
    "issue": ["重複扣款", "扣款兩次"],
    "state": "open",
    "next_action": "verify",
}
ANSWER = {"ticket": "VG-1", "issue": "扣款兩次", "state": " OPEN ", "next_action": "verify"}


def stream(*events):
    return io.BytesIO(b"".join(json.dumps(event).encode() + b"\n" for event in events))


def answer(content, provider="local", **routing):
    return {
        "type": "result",
        "data": {"id": "request-1", "provider": provider, "model": "sample", "routing": routing, "content": content},
    }


class ComparisonTests(unittest.TestCase):
    def test_scores_format_fields_and_usability_separately(self):
        cases = [
            ("broken JSON", False, 0, False),
            (f"```json\n{json.dumps(ANSWER)}\n```", False, 0, False),
            ("[]", True, 0, False),
            (json.dumps({**ANSWER, "issue": "配送逾時"}), True, 3, False),
            (json.dumps(ANSWER), True, 4, True),
        ]
        for content, parsed, correct, usable in cases:
            with self.subTest(content=content):
                score = score_answer(content, EXPECTED)
                self.assertEqual(score["json_parsed"], parsed)
                self.assertEqual(score["quality_fields"], correct)
                self.assertEqual(score["usable_summary"], usable)
                if parsed:
                    self.assertEqual(sum(score["field_matches"].values()), correct)
                else:
                    self.assertIsNone(score["field_matches"])

    def test_only_the_failed_repetition_is_removed_from_the_common_subset(self):
        rows = []
        for repeat in range(3):
            for mode in MODES:
                row = {"mode": mode, "repeat": repeat, "case": "one"}
                if (repeat, mode) == (0, "cloud"):
                    row["outcome"] = "failed"
                elif (repeat, mode) == (2, "cloud"):
                    row.update(outcome="policy_redirected", provider="local")
                    row.update(score_answer(json.dumps(ANSWER), EXPECTED))
                else:
                    row.update(outcome="success", provider="local" if mode == "auto" else mode)
                    row.update(score_answer(json.dumps(ANSWER) if repeat == 1 else "invalid", EXPECTED))
                rows.append(row)
        report = summarize(rows)
        self.assertEqual(report["paired_trials"], [{"case": "one", "repeat": 1}])
        self.assertEqual(report["excluded_trial_count"], 2)
        cloud = report["groups"]["cloud"]
        self.assertEqual(cloud["paired_count"], 1)
        self.assertEqual(cloud["outcomes"]["policy_redirected"], 1)
        self.assertEqual(cloud["quality"]["usable_summary_rate"], 2 / 3)
        local = report["groups"]["local"]
        self.assertEqual(local["quality"]["json_parse_rate"], 1 / 3)
        self.assertEqual(local["quality"]["scored_fields"], len(FIELDS))

    def test_multiturn_request_preserves_history_and_reports_fallback(self):
        case = {"id": "one", "expected": EXPECTED, "messages": [
            {"role": "user", "content": "初報"},
            {"role": "assistant", "content": "收到"},
            {"role": "user", "content": "更正"},
        ]}
        validate_cases([case])
        response = stream(
            {"type": "fallback", "from": "cloud", "to": "local"},
            answer(json.dumps(ANSWER), fallback_from="cloud"),
        )
        with patch("compare.http", return_value=response) as http:
            row = request_case("http://localhost", "cloud", case, 0, "摘要\n")
        body = http.call_args.args[2]
        self.assertEqual(body["messages"], [
            *case["messages"][:2], {"role": "user", "content": "摘要\n更正"},
        ])
        self.assertEqual(case["messages"][-1]["content"], "更正")
        self.assertEqual(row["outcome"], "fallback_answered")
        self.assertEqual(row["fallback_from"], "cloud")
        self.assertEqual(row["history_messages"], 2)
        self.assertNotIn("answer", row)

    def test_raw_answer_recording_is_opt_in(self):
        case = {"id": "one", "expected": EXPECTED, "ticket": "synthetic"}
        with patch("compare.http", return_value=stream(answer("raw development answer"))):
            row = request_case("http://localhost", "local", case, 0, save_answers=True)
        self.assertEqual(row["answer"], "raw development answer")

    def test_fallback_is_retained_when_the_response_also_fails(self):
        case = {"id": "one", "expected": EXPECTED, "ticket": "synthetic"}
        response = stream(
            {"type": "fallback", "from": "cloud", "to": "local"},
            {"type": "error", "code": "GatewayError"},
        )
        with patch("compare.http", return_value=response):
            row = request_case("http://localhost", "cloud", case, 0)
        self.assertEqual(row["outcome"], "failed")
        self.assertEqual(row["fallback_from"], "cloud")

    def test_multiturn_cases_do_not_train_standalone_profiles(self):
        standalone = {
            "case": "standalone", "mode": "local", "outcome": "success",
            "provider": "local", "provider_name": "local", "configured_model": "test",
            "classification": {
                "context": "standalone", "disposition": "ready", "intent": "extract", "context_chars": 120,
            },
            "history_messages": 0, "quality_fields": 4, "first_text_ms": 20,
            "local_generation_assumption_usd": 0.001,
        }
        multiturn = {**standalone, "case": "multiturn", "history_messages": 2, "quality_fields": 0}
        profiles = measured_profiles([standalone, multiturn])
        self.assertEqual(len(profiles), 1)
        self.assertEqual(profiles[0]["samples"], 1)
        self.assertEqual(profiles[0]["quality"], 1.0)

    def test_fixture_splits_are_valid_and_use_the_same_prompt(self):
        root = Path(__file__).parent
        legacy = json.loads((root / "support_tickets.json").read_text())
        dev = json.loads((root / "support_tickets_zh_hant_development.json").read_text())
        heldout = json.loads((root / "support_tickets_zh_hant_heldout.json").read_text())
        for fixture in (legacy, dev, heldout):
            validate_cases(fixture["cases"])
        self.assertEqual(len(heldout["cases"]), 24)
        self.assertEqual(dev["prompt"], heldout["prompt"])
        self.assertTrue(
            {case["id"] for case in dev["cases"]}.isdisjoint(case["id"] for case in heldout["cases"])
        )
        self.assertTrue(any(len(case_messages(case, "")) > 1 for case in heldout["cases"]))


if __name__ == "__main__":
    unittest.main()
