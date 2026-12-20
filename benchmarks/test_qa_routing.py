import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from qa_routing import check_runtime_auto, freeze_slice, measured_qa

HERE = Path(__file__).parent


def fixture(split, prefix, titles, per_title):
    cases = []
    for title in titles:
        for index in range(per_title):
            name = "short" if index % 2 == 0 else "long"
            cases.append({
                "id": f"drcd-{prefix}-{title}-{index}", "slice": name, "source_id": f"{prefix}{title}{index}",
                "title": title, "context": f"{title}的第{index}個標籤是甲。", "question": f"{title}的第{index}個標籤？",
                "references": ["甲"],
            })
    sources = ("dev", "test") if split == "development" else ("test", "dev")
    return {
        "name": split, "kind": "qa", "split": split, "prompt": "P",
        "provenance": {"source_sha256": sources[0], "counterpart_sha256": sources[1], "seed": 1},
        "cases": cases,
    }


def row(mode, case, outcome="success", exact=True, ms=100):
    item = {"mode": mode, "case": case["id"], "repeat": 0, "slice": case["slice"], "outcome": outcome}
    if outcome == "success":
        item.update(exact_match=exact, f1=1.0 if exact else 0.0, first_text_ms=ms, provider=mode,
                    provider_name=mode, model=f"{mode}-m")
    return item


def report(data, split, rows, deployment="d"):
    return {
        "fixture_kind": "qa", "dataset_split": split, "repeats_per_mode_and_case": 1,
        "dataset_sha256": hashlib.sha256(data).hexdigest(), "deployment": deployment,
        "gateway_build": "b", "runner_source_sha256": "r", "requests": rows,
    }


def rows_for(cases, local_exact, cloud_exact, blocked=()):
    rows = []
    for case in cases:
        rows.append(row("local", case, exact=local_exact(case)))
        if case["id"] in blocked:
            rows.append({"mode": "cloud", "case": case["id"], "repeat": 0, "slice": case["slice"],
                         "outcome": "policy_redirected"})
        else:
            rows.append(row("cloud", case, exact=cloud_exact(case)))
    return rows


class RoutingTests(unittest.TestCase):
    def test_budgeted_candidate_emits_only_the_calibrated_context_range(self):
        cases = fixture("development", "dev", ["x"], 60)["cases"]
        trials = {}
        for index, case in enumerate(cases):
            cloud = row("cloud", case, exact=index % 8 != 0)
            cloud["classification"] = {
                "intent": "grounded_qa", "intent_source": "rules", "context": "standalone",
                "disposition": "ready", "context_chars": 700 + index,
            }
            trials[case["id"]] = {"local": row("local", case, exact=False), "cloud": cloud}
        slices = {
            sl: freeze_slice([modes for modes in trials.values() if modes["cloud"]["slice"] == sl], True)
            for sl in ("short", "long")
        }
        config = measured_qa(slices, trials, "second/model", 0.001, {"short": "local", "long": "cloud"}, True)
        self.assertEqual(len(config["profiles"]), 1)
        profile = config["profiles"][0]
        self.assertEqual(profile["intent"], "grounded_qa")
        self.assertEqual((profile["min_context_chars"], profile["max_context_chars"]), (701, 759))

    def test_runtime_check_compares_initial_routes_and_actual_scores(self):
        cases = {case["id"]: case for case in fixture("heldout", "test", ["x"], 2)["cases"]}
        ids = list(cases)
        trials = {c: {"local": row("local", cases[c], exact=False), "cloud": row("cloud", cases[c])} for c in ids}
        routes = {side: {c: trials[c][side] for c in ids} for side in ("local", "cloud")}
        routes["candidate"] = {ids[0]: routes["local"][ids[0]], ids[1]: routes["cloud"][ids[1]]}
        auto_rows = [{**routes["candidate"][c], "mode": "auto", "initial_provider": "local"} for c in ids]
        result = check_runtime_auto({"requests": auto_rows}, ids, cases, routes, trials, set(ids), True)
        self.assertEqual(result["initial_route_mismatches"], [ids[1]])
        self.assertFalse(result["passed"])

    def test_exact_ten_point_improvement_meets_threshold(self):
        cases = fixture("development", "dev", ["x"], 30)["cases"]
        rows = [
            {"local": row("local", case, exact=i < 21), "cloud": row("cloud", case, exact=i < 24)}
            for i, case in enumerate(cases)
        ]
        self.assertEqual(freeze_slice(rows)["selected"], "cloud")

    def write(self, work, name, value):
        path = Path(work) / name
        data = json.dumps(value, ensure_ascii=False).encode()
        path.write_bytes(data)
        return path, data

    def run_cli(self, *args):
        return subprocess.run([sys.executable, str(HERE / "qa_routing.py"), *map(str, args)],
                              capture_output=True, text=True)

    def freeze(self, work):
        dev = fixture("development", "dev", [f"d{i}" for i in range(30)], 2)
        path, data = self.write(work, "dev.json", dev)
        rows = rows_for(dev["cases"], lambda c: False, lambda c: c["slice"] == "short")
        rpath, _ = self.write(work, "dev-report.json", report(data, "development", rows))
        out = Path(work) / "decision.json"
        result = self.run_cli("freeze", "--fixture", path, "--report", rpath, "--output", out)
        self.assertEqual(result.returncode, 0, result.stderr)
        return out

    def test_freeze_selects_by_slice(self):
        with tempfile.TemporaryDirectory() as work:
            decision = json.loads(self.freeze(work).read_text())
            self.assertEqual(decision["mapping"], {"short": "cloud", "long": "local"})

    def test_validate_routes_and_redirects_local(self):
        with tempfile.TemporaryDirectory() as work:
            decision = self.freeze(work)
            held = fixture("heldout", "test", [f"h{i}" for i in range(20)], 2)
            path, data = self.write(work, "held.json", held)
            blocked = {held["cases"][0]["id"]}
            rows = rows_for(held["cases"], lambda c: c["slice"] == "long", lambda c: c["slice"] == "short", blocked)
            rpath, _ = self.write(work, "held-report.json", report(data, "heldout", rows))
            out = Path(work) / "validation.json"
            result = self.run_cli("validate", "--decision", decision, "--fixture", path, "--report", rpath,
                                  "--output", out)
            self.assertEqual(result.returncode, 0, result.stderr)
            value = json.loads(out.read_text())
            self.assertEqual(value["policy_disallowed_samples"]["count"], 1)
            self.assertAlmostEqual(value["simulated_route_share"]["cloud"], 19 / 40)
            self.assertAlmostEqual(value["groups"]["candidate"]["overall"]["exact"], 39 / 40)
            self.assertEqual(value["conclusion"], "two_way_routing_supported")

    def test_validate_rejects_mismatch_and_overlap(self):
        with tempfile.TemporaryDirectory() as work:
            decision = self.freeze(work)
            held = fixture("heldout", "test", [f"h{i}" for i in range(5)], 2)
            path, data = self.write(work, "held.json", held)
            rows = rows_for(held["cases"], lambda c: True, lambda c: True)
            rpath, _ = self.write(work, "bad.json", report(data, "heldout", rows, deployment="other"))
            result = self.run_cli("validate", "--decision", decision, "--fixture", path, "--report", rpath,
                                  "--output", Path(work) / "a.json")
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("deployment", result.stderr)
            held = fixture("heldout", "test", ["d0"], 2)
            path, data = self.write(work, "overlap.json", held)
            rpath, _ = self.write(work, "overlap-report.json",
                                  report(data, "heldout", rows_for(held["cases"], lambda c: True, lambda c: True)))
            result = self.run_cli("validate", "--decision", decision, "--fixture", path, "--report", rpath,
                                  "--output", Path(work) / "b.json")
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("overlaps", result.stderr)


if __name__ == "__main__":
    unittest.main()
