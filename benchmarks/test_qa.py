import io
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

import compare
from compare import (
    case_messages, passed, request_case, score_answer, score_qa, summarize, validate_cases,
)
from prepare_drcd import normalize, short_evidence
from test_compare import ANSWER, EXPECTED, answer, stream

HERE = Path(__file__).parent


def article(title, paragraphs, prefix):
    return {
        "id": prefix,
        "title": title,
        "paragraphs": [
            {"id": f"{prefix}-{index}", "context": context, "qas": [
                {"id": f"{prefix}-{index}-{number}", "question": question,
                 "answers": [{"text": text, "answer_start": context.index(text)} for text in answers]}
                for number, (question, answers) in enumerate(qas)
            ]}
            for index, (context, qas) in enumerate(paragraphs)
        ],
    }


def garden(prefix, title, count):
    paragraphs = []
    for index in range(count):
        context = f"{title}第{index}區種了{index + 3}棵桂花樹，園丁每週三澆水。"
        paragraphs.append((context, [(f"{title}第{index}區種了幾棵桂花樹？", [f"{index + 3}棵", f"{index + 3}棵桂花樹"])]))
    return article(title, paragraphs, prefix)


DEV = {"data": [
    garden("d1", "東園", 3),
    garden("d2", "西園", 3),
    garden("d3", "共用園", 2),
    garden("d4", "未審園", 2),
    article("南園", [("南園的池塘有八隻白鵝。", [("北園池塘有幾隻鵝？", ["八隻"])])], "d5"),
]}
TEST = {"data": [
    garden("t1", "北林", 3),
    garden("t2", "中林", 3),
    garden("t3", "共用園", 2),
    article("北岸", [("北岸池塘有八隻白鵝。", [("北園池塘有幾隻鵝 ?", ["八隻"])])], "t4"),
]}
ALLOWLIST = {"name": "synthetic", "titles": ["東園", "西園", "共用園", "南園", "北林", "中林", "北岸"]}


class PrepareTests(unittest.TestCase):
    def test_short_evidence_keeps_complete_sentences_with_every_reference(self):
        passage = "前言。東區有三棵樹。西區有五棵。後記。"
        answers = [{"answer_start": passage.index(text), "text": text} for text in ("三棵樹", "五棵")]
        self.assertEqual(short_evidence(passage, answers, 30), "東區有三棵樹。西區有五棵。")
        self.assertIsNone(short_evidence(passage, answers, 8))
        self.assertIsNone(short_evidence(passage, [{"answer_start": 0, "text": "三棵樹"}], 30))

    def build(self, work, output, *extra):
        return subprocess.run([
            sys.executable, str(HERE / "prepare_drcd.py"),
            "--dev", str(work / "dev.json"), "--test", str(work / "test.json"),
            "--source-revision", "0123456789abcdef", "--source-url", "https://example.invalid/drcd",
            "--allowlist", str(work / "allow.json"), "--output-dir", str(output),
            "--dev-count", "4", "--holdout-count", "4", *extra,
        ], capture_output=True, text=True)

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.work = Path(self.temp.name)
        for name, value in (("dev.json", DEV), ("test.json", TEST), ("allow.json", ALLOWLIST)):
            (self.work / name).write_text(json.dumps(value, ensure_ascii=False))

    def tearDown(self):
        self.temp.cleanup()

    def fixtures(self, output):
        return [json.loads((output / f"drcd-{split}.json").read_text()) for split in ("development", "heldout")]

    def test_builds_deterministic_separated_fixtures(self):
        first, second = self.work / "a", self.work / "b"
        self.assertEqual(self.build(self.work, first).returncode, 0)
        self.assertEqual(self.build(self.work, second).returncode, 0)
        for split in ("development", "heldout"):
            self.assertEqual((first / f"drcd-{split}.json").read_bytes(), (second / f"drcd-{split}.json").read_bytes())
        dev, heldout = self.fixtures(first)
        self.assertEqual((dev["split"], heldout["split"]), ("development", "heldout"))
        self.assertEqual(dev["prompt"], heldout["prompt"])
        for fixture in (dev, heldout):
            self.assertEqual(fixture["kind"], "qa")
            validate_cases(fixture["cases"], "qa")
            self.assertEqual(fixture["provenance"]["slices"], {"long": 2, "short": 2})
            self.assertEqual(fixture["provenance"]["source_revision"], "0123456789abcdef")
            self.assertEqual(len(fixture["provenance"]["source_sha256"]), 64)
            for case in fixture["cases"]:
                self.assertEqual(case["id"], f"drcd-{'dev' if fixture is dev else 'test'}-{case['source_id']}")
                self.assertEqual(len(case["references"]), 2)
                if case["slice"] == "long":
                    self.assertIn("\n\n", case["context"])

    def test_no_title_question_or_unreviewed_leakage(self):
        self.assertEqual(self.build(self.work, self.work / "out").returncode, 0)
        dev, heldout = self.fixtures(self.work / "out")
        titles = [{case["title"] for case in fixture["cases"]} for fixture in (dev, heldout)]
        self.assertTrue(titles[0].isdisjoint(titles[1]))
        everything = titles[0] | titles[1]
        self.assertNotIn("共用園", everything)
        self.assertNotIn("未審園", everything)
        self.assertFalse({"南園", "北岸"} & everything)
        questions = [normalize(case["question"]) for fixture in (dev, heldout) for case in fixture["cases"]]
        self.assertEqual(len(questions), len(set(questions)))
        self.assertTrue({case["id"] for case in dev["cases"]}.isdisjoint(case["id"] for case in heldout["cases"]))

    def test_refuses_repository_output_and_overwrite(self):
        inside = self.build(self.work, HERE / "drcd-out")
        self.assertNotEqual(inside.returncode, 0)
        self.assertFalse((HERE / "drcd-out").exists())
        self.assertEqual(self.build(self.work, self.work / "out").returncode, 0)
        self.assertNotEqual(self.build(self.work, self.work / "out").returncode, 0)

    def test_insufficient_holdout_writes_nothing(self):
        result = self.build(self.work, self.work / "out", "--holdout-count", "40")
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse((self.work / "out").exists())


CASE = {
    "id": "qa-1", "slice": "short", "title": "東園", "source_id": "x",
    "context": "東園種了三棵桂花樹，由 Lin Garden 管理。", "question": "東園種了幾棵桂花樹？",
    "references": ["三棵", "三棵桂花樹"],
}


class ScoringTests(unittest.TestCase):
    def test_exact_match_normalizes_width_case_punctuation_and_space(self):
        self.assertTrue(score_qa(" 「三棵」。", CASE["references"])["exact_match"])
        self.assertTrue(score_qa("ＬＩＮ  garden!", ["Lin Garden"])["exact_match"])
        self.assertFalse(score_qa("三棵樹", CASE["references"])["exact_match"])
        for answer in ("1/5", "1:5", "-1.5", "1.5%"):
            self.assertFalse(score_qa(answer, ["1.5"])["exact_match"])

    def test_lenient_match_accepts_small_wording_and_format_differences(self):
        for answer in ("長達85天", "**85天**\n\n段落中提到85天", "85"):
            self.assertTrue(score_qa(answer, ["85天"])["lenient_match"], answer)
        for answer in ("經過長達85天的鬥爭最終成功", "資料不足", "8"):
            self.assertFalse(score_qa(answer, ["85天"])["lenient_match"], answer)

    def test_f1_uses_chinese_characters_and_latin_tokens(self):
        self.assertAlmostEqual(score_qa("三棵樹", ["三棵"])["f1"], 0.8)
        self.assertAlmostEqual(score_qa("Lin", ["Lin Garden"])["f1"], 2 / 3)
        self.assertAlmostEqual(score_qa("林Lin園", ["Lin"])["f1"], 0.5)
        self.assertEqual(score_qa("三棵桂花樹", CASE["references"])["f1"], 1.0)

    def test_empty_or_missing_answers_score_zero(self):
        for content in ("", "。", None, ["三棵"]):
            score = score_qa(content, CASE["references"])
            self.assertEqual((score["exact_match"], score["f1"], score["answer_empty"]), (False, 0.0, True))

    def test_validation_requires_extractive_references_and_explicit_shape(self):
        validate_cases([CASE], "qa")
        for bad in (
            {**CASE, "references": ["四棵"]},
            {**CASE, "references": []},
            {**CASE, "references": ["，"]},
            {**CASE, "slice": "medium"},
            {**CASE, "expected": EXPECTED},
        ):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                validate_cases([bad], "qa")
        with self.assertRaises((ValueError, KeyError)):
            validate_cases([CASE])
        with self.assertRaises(ValueError):
            validate_cases([{"id": "t", "expected": EXPECTED, "ticket": "synthetic"}], "qa")


class RequestTests(unittest.TestCase):
    def test_references_and_title_are_not_sent_and_answer_is_not_kept(self):
        with patch("compare.http", return_value=stream(answer("三棵"))) as http:
            row = request_case("http://localhost", "local", CASE, 0, "提示\n\n", kind="qa")
        body = http.call_args.args[2]
        self.assertEqual(set(body), {"provider_selection", "temperature", "messages"})
        self.assertEqual(body["messages"], [
            {"role": "user", "content": "提示\n\n段落：\n" + CASE["context"] + "\n\n問題：" + CASE["question"]},
        ])
        self.assertNotIn("東園種了三棵桂花樹，由 Lin Garden 管理。三棵", json.dumps(body, ensure_ascii=False))
        self.assertNotIn("references", json.dumps(body))
        self.assertEqual((row["exact_match"], row["f1"], row["slice"]), (True, 1.0, "short"))
        self.assertNotIn("answer", row)
        self.assertNotIn("json_parsed", row)

    def test_failures_keep_denominators_and_pairs_count_discordance(self):
        rows = []
        outcomes = {
            ("a", "local"): ("success", "三棵"), ("a", "cloud"): ("success", "三棵樹"), ("a", "auto"): ("success", "三棵"),
            ("b", "local"): ("success", "四棵"), ("b", "cloud"): ("success", "三棵"), ("b", "auto"): ("success", "三棵"),
            ("c", "local"): ("failed", None), ("c", "cloud"): ("policy_denied", None), ("c", "auto"): ("success", "三棵"),
        }
        for (case, mode), (outcome, content) in outcomes.items():
            row = {"case": case, "mode": mode, "repeat": 0, "outcome": outcome, "slice": "long" if case == "a" else "short"}
            if content:
                row.update(score_qa(content, CASE["references"]), provider="local" if mode == "auto" else mode)
            rows.append(row)
        report = summarize(rows, "qa")
        self.assertEqual(report["paired_case_ids"], ["a", "b"])
        cloud = report["groups"]["cloud"]["quality"]
        self.assertEqual((cloud["requests"], cloud["answered"], cloud["exact_matches"]), (3, 2, 1))
        self.assertEqual(cloud["exact_match_rate_all_requests"], 1 / 3)
        self.assertEqual(cloud["exact_match_rate_answered"], 1 / 2)
        self.assertEqual(cloud["unanswered_by_outcome"], {"policy_denied": 1})
        self.assertAlmostEqual(cloud["f1_mean_all_requests"], 1.8 / 3)
        self.assertEqual(report["groups"]["local"]["quality_by_slice"]["long"]["exact_matches"], 1)
        pair = report["paired_comparison"]["local_vs_cloud"]
        self.assertEqual(
            (pair["exact_match_both"], pair["exact_match_first_only"], pair["exact_match_second_only"], pair["exact_match_neither"]),
            (0, 1, 1, 0),
        )
        self.assertEqual((pair["f1_first_higher"], pair["f1_second_higher"]), (1, 1))
        self.assertEqual(report["groups"]["auto"]["routes"]["final_provider"], {"local": 3})


class TicketCompatibilityTests(unittest.TestCase):
    def test_ticket_fixtures_default_to_ticket_scoring(self):
        for name in ("support_tickets.json", "support_tickets_zh_hant_tuning_heldout.json"):
            fixture = json.loads((HERE / name).read_text())
            self.assertNotIn("kind", fixture)
            validate_cases(fixture["cases"])
        row = {"case": "t", "mode": "local", "repeat": 0, "outcome": "success", "provider": "local"}
        row.update(score_answer(json.dumps(ANSWER), EXPECTED))
        self.assertTrue(passed(row))
        self.assertFalse(passed({**row, **score_answer("invalid", EXPECTED)}))
        report = summarize([{**row, "mode": mode} for mode in compare.MODES])
        self.assertNotIn("paired_comparison", report)
        self.assertNotIn("routes", report["groups"]["local"])
        self.assertEqual(report["groups"]["local"]["paired_quality_fields_fraction"], 1.0)
        self.assertEqual(report["groups"]["local"]["quality"]["usable_summaries"], 1)
        self.assertEqual(case_messages({"ticket": "x"}, "p"), [{"role": "user", "content": "px"}])


class MainTests(unittest.TestCase):
    def run_main(self, fixture, *extra):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "fixture.json"
            path.write_text(json.dumps(fixture, ensure_ascii=False))
            output = Path(temp) / "report.json"

            def fake_http(base, route, body=None):
                if route.startswith("/v1/veilgate/chat/stream"):
                    mode = body["provider_selection"]
                    provider = "local" if mode == "auto" else mode
                    return stream(
                        {"type": "routed", "provider": provider},
                        {"type": "generation_started", "provider": provider, "provider_name": provider, "model": "m"},
                        {"type": "result", "data": {
                            "id": f"r-{mode}", "provider": provider, "model": "m",
                            "routing": {"provider_name": provider, "rule": "test"}, "content": "三棵",
                        }},
                    )
                if route.startswith("/v1/veilgate/requests"):
                    return io.BytesIO(b'{"data": []}')
                return io.BytesIO(b'{"local_model": "m"}')

            argv = ["compare.py", "--fixture", str(path), "--deployment", "test", "--warmup", "0",
                    "--repeats", "1", "--output", str(output), *extra]
            with patch("compare.http", side_effect=fake_http), patch.object(sys, "argv", argv):
                code = compare.main()
            return code, json.loads(output.read_text())

    def qa_fixture(self, split="development"):
        return {"name": "qa", "kind": "qa", "split": split, "prompt": "提示\n\n",
                "provenance": {"source": "synthetic"}, "cases": [CASE]}

    def test_qa_report_has_identity_and_no_routing_exports(self):
        code, report = self.run_main(self.qa_fixture(), "--gateway-build", "sha256:abc")
        self.assertEqual(code, 0)
        self.assertEqual((report["fixture_kind"], report["dataset_split"]), ("qa", "development"))
        self.assertEqual(report["dataset_provenance"], {"source": "synthetic"})
        self.assertEqual(report["gateway_build"], "sha256:abc")
        self.assertEqual(report["gateway_config"], {"local_model": "m"})
        self.assertEqual(report["evidence_profile_measurements"], [])
        self.assertEqual(report["evidence_profile_candidates"], [])
        self.assertIsNone(report["routing_recommendation"])
        self.assertIsNone(report["offline_replay"])
        self.assertFalse(report["answers_saved"])
        self.assertTrue(all("answer" not in row for row in report["requests"]))
        self.assertEqual(report["routing_quality"]["auto_answers_passing_rubric_on_eligible_trials"], 1)

    def test_qa_requires_build_explicit_metadata_and_no_issue_review(self):
        for fixture, extra in (
            (self.qa_fixture(), ()),
            ({key: value for key, value in self.qa_fixture().items() if key != "split"}, ("--gateway-build", "b")),
            ({key: value for key, value in self.qa_fixture().items() if key != "provenance"}, ("--gateway-build", "b")),
            (self.qa_fixture(), ("--gateway-build", "b", "--issue-review-output", "/tmp/never.json")),
            (self.qa_fixture(), ("--gateway-build", "b", "--save-answers")),
            (self.qa_fixture("heldout"), ("--gateway-build", "b", "--save-answers")),
        ):
            with self.subTest(extra=extra), patch("sys.stderr", io.StringIO()), self.assertRaises(SystemExit):
                self.run_main(fixture, *extra)


if __name__ == "__main__":
    unittest.main()
