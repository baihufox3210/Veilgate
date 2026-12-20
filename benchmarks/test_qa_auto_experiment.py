import unittest

from prepare_qa_mix import extend
from qa_auto_experiment import choose, escalation_reason, evaluate, priority


def trial(case, *, blocked=False, local_matches=False, verbatim=False):
    classification = {
        "intent": "grounded_qa", "intent_source": "rules", "context": "standalone",
        "disposition": "ready",
    }
    return {
        "local": {"outcome": "success", "qa_answer_in_passage": verbatim,
                  "exact_match": local_matches, "first_text_ms": 10, "total_ms": 20,
                  "classification": classification},
        "cloud": {"outcome": "policy_redirected" if blocked else "success",
                  "exact_match": True, "first_text_ms": 30, "total_ms": 40},
    }


class AutoExperimentTests(unittest.TestCase):
    def test_ambiguous_sentences_receive_higher_priority(self):
        clear = {"context": "遊客中心位於東門。售票時間到傍晚。", "question": "遊客中心位於哪裡？"}
        ambiguous = {**clear, "context": "遊客中心位於東門。遊客中心位於南門。"}
        self.assertGreater(priority(ambiguous, 1), priority(clear, 1))

    def test_cascade_preserves_budget_and_excludes_policy(self):
        base = {"context": "甲乙丙", "question": "甲乙在哪裡？", "slice": "short"}
        cases = {"keep": base, "blocked": base, "retry": base, "history": {**base, "history": [1]}}
        trials = {key: trial(case, blocked=key == "blocked", verbatim=key == "keep")
                  for key, case in cases.items()}
        self.assertEqual(choose(cases, trials, 2, "cascade", 0.5), {"retry", "history"})
        self.assertEqual(choose(cases, trials, 0, "cascade", 1), set())
        result = evaluate(cases, trials, {"retry"}, cascade=True)
        self.assertEqual(result["exact"], 1)
        self.assertEqual(result["estimated_total_p95_ms"], 60)
        self.assertEqual(result["estimated_first_text_p95_ms"], 50)

    def test_shadow_reports_missing_support_and_truncation(self):
        self.assertEqual(escalation_reason({"outcome": "success", "qa_abstained": True}), "abstained")
        self.assertEqual(escalation_reason({"outcome": "success", "qa_answer_in_passage": True, "answer_tokens": 7}), "long_verbatim")
        self.assertIsNone(escalation_reason({"outcome": "success", "qa_answer_in_passage": True, "answer_tokens": 6}))
        self.assertEqual(escalation_reason({"outcome": "success", "finish_reason": "length"}), "truncated")
        self.assertIsNone(escalation_reason({"outcome": "success", "qa_answer_in_passage": True}))

    def test_derived_stress_questions_preserve_source_identity(self):
        original = [{"id": str(i), "context": "園區在東門。", "question": "在哪裡？", "references": ["東門"]}
                    for i in range(4)]
        mix = extend({"name": "example", "provenance": {}, "cases": original}, 9, 2)
        self.assertEqual(len({case["id"] for case in mix["cases"]}), 8)
        self.assertEqual(mix["provenance"]["authored_questions"], 4)
        self.assertEqual(mix["cases"][-1]["question"], "在哪裡？")
        self.assertEqual([m["role"] for m in mix["cases"][-1]["history"]], ["user", "assistant", "user"])


if __name__ == "__main__":
    unittest.main()
