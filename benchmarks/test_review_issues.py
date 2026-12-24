import json
from pathlib import Path
import unittest
from unittest.mock import patch

from compare import request_case, score_answer
from review_issues import calibration_packet, digest, encode, make_packet, score_calibration, score_review
from test_compare import ANSWER, EXPECTED, answer, stream


class IssueReviewTests(unittest.TestCase):
    def setUp(self):
        self.case = {"id": "one", "ticket": "合成工單 VG-1 重複扣款", "expected": EXPECTED}
        self.rows = []
        for mode, state in (("local", "open"), ("cloud", "wrong"), ("auto", "open")):
            content = json.dumps({**ANSWER, "issue": "多扣了一筆", "state": state})
            with patch("compare.http", return_value=stream(answer(content))):
                self.rows.append(request_case("http://localhost", mode, self.case, 0, review_issues=True))
        self.rows.append({
            "mode": "local", "case": "one", "repeat": 1, "outcome": "success",
            **score_answer("invalid JSON", EXPECTED),
        })
        self.candidates = make_packet(self.rows, [self.case])
        self.report = encode({
            "dataset": "test",
            "summary": {"groups": dict.fromkeys(("local", "cloud", "auto")), "paired_trials": [{"case": "one", "repeat": 0}]},
            "requests": self.rows,
        })
        self.packet = {"report_sha256": digest(self.report), "candidates": self.candidates}
        self.review = {
            "packet_sha256": digest(encode(self.packet)),
            "reviewer": "Blind reviewer",
            "verdicts": [{"id": self.candidates[0]["id"], "verdict": "equivalent", "reason": "同為重複扣款"}],
        }

    def test_packet_deduplicates_without_exposing_modes_and_preserves_strict_scores(self):
        self.assertEqual(len(self.candidates), 1)
        self.assertEqual(set(self.candidates[0]), {"id", "case", "messages", "expected_issue", "candidate_issue"})
        self.assertNotIn("_review_issue", self.report.decode())
        self.assertNotIn("多扣了一筆", self.report.decode())
        self.assertTrue(all(not row["usable_summary"] for row in self.rows))

    def test_review_cannot_rescue_bad_format_or_another_wrong_field(self):
        scored = score_review(self.report, self.packet, self.review)
        group = scored["groups"]
        self.assertEqual(group["local"]["all"]["usable_summary_rate_with_review"], .5)
        self.assertEqual(group["local"]["paired"]["usable_summary_rate_with_review"], 1)
        self.assertEqual(group["cloud"]["all"]["issue_matches_with_review"], 1)
        self.assertEqual(group["cloud"]["all"]["usable_summaries_with_review"], 0)
        self.assertEqual(scored["paired_local_vs_cloud"]["strict"]["neither_usable"], 1)
        self.assertEqual(scored["paired_local_vs_cloud"]["with_review"]["local_only"], 1)

    def test_rejects_unrelated_reports_and_partial_verdicts(self):
        with self.assertRaisesRegex(ValueError, "different benchmark report"):
            score_review(self.report + b" ", self.packet, self.review)
        with self.assertRaisesRegex(ValueError, "exactly one verdict"):
            score_review(self.report, self.packet, {**self.review, "verdicts": []})

    def test_uncertain_and_different_answers_do_not_rescue_summaries(self):
        for verdict in ("uncertain", "different"):
            with self.subTest(verdict=verdict):
                review = {**self.review, "verdicts": [{**self.review["verdicts"][0], "verdict": verdict}]}
                scored = score_review(self.report, self.packet, review)
                self.assertEqual(scored["groups"]["auto"]["all"]["rescued_summaries"], 0)

    def test_calibration_packet_hides_labels_and_penalizes_accepting_uncertain_answers(self):
        path = Path(__file__).with_name("issue_review_calibration_zh_hant.json")
        fixture = json.loads(path.read_bytes())
        packet, labels = calibration_packet(fixture)
        self.assertEqual(len(labels), 18)
        self.assertNotIn("expected_verdict", encode(packet).decode())
        key = next(key for key, label in labels.items() if label == "uncertain")
        verdicts = {**labels, key: "equivalent"}
        review = {
            "packet_sha256": digest(encode(packet)), "reviewer": "Blind reviewer",
            "verdicts": [{"id": key, "verdict": label, "reason": "test"} for key, label in verdicts.items()],
        }
        result = score_calibration(fixture, review)
        self.assertEqual(result["equivalent_recall"], 1)
        self.assertEqual(result["false_acceptance_rate"], 1 / 12)
        self.assertEqual(result["confusion"]["uncertain"]["equivalent"], 1)


if __name__ == "__main__":
    unittest.main()
