"""T07, T10, T22, T23 and T24: what the evaluation may claim."""

import copy
import json
import subprocess
import unittest
from pathlib import Path

import base
import analyze
import cache
import common
import evaluate
import report


class Data(unittest.TestCase):
    def test_tr10_needs_all_original_cache_hits_and_no_changed_calls(self):
        rows = [dict(strategy=s, context=c, step=i, cached=int(i not in cold), equal=True, calls_equal=True)
                for (s, c), (n, cold) in cache.CONTROL.items() for i in range(n)]
        result = analyze.tr10(rows)
        self.assertEqual((result["status"], result["compared"], result["original_hits_reused"]), ("passed", 94, 74))
        self.assertEqual(analyze.tr10(rows[:-1] + rows[:1])["status"], "failed")
        self.assertEqual(analyze.tr10([{**r, "cached": 0} for r in rows])["status"], "failed")
        rows[9].update(equal=False, calls_equal=False, fresh_repeats=True,
                       fresh=["cold"], reused=["warm"], uncached_path=["cold"])
        self.assertEqual(analyze.tr10(rows)["status"], "failed")

    def test_catalog_is_current_and_every_schema_is_understood(self):
        tool = Path(common.__file__).parent / "catalog.py"
        subprocess.run(["python3", tool, "--check"], check=True)
        rows = subprocess.run([common.BIN, "show", common.CATALOG], capture_output=True, text=True,
                              check=True).stdout.splitlines()
        self.assertEqual(len(rows), 92)
        self.assertFalse([r for r in map(json.loads, rows) if r["unchecked"]])

    def test_t22_an_edited_or_overlapping_split_stops_the_run(self):
        good = json.loads((common.CONFIG / "splits.json").read_text())
        common.verify(copy.deepcopy(good))
        edited = copy.deepcopy(good)
        edited["splits"]["train"]["requests"].pop()
        with self.assertRaisesRegex(ValueError, "edited"):
            common.verify(edited)
        overlap = copy.deepcopy(good)
        overlap["splits"]["train"]["groups"].append(overlap["splits"]["validation"]["groups"][0])
        del overlap["sha256"]
        overlap["sha256"] = common.sha(overlap)
        with self.assertRaisesRegex(ValueError, "is in"):
            common.verify(overlap)
        stale = copy.deepcopy(good)
        stale["inputs"]["queries.txt"] = "0" * 64
        del stale["sha256"]
        stale["sha256"] = common.sha(stale)
        with self.assertRaisesRegex(ValueError, "changed after"):
            common.verify(stale)

    def test_families_never_cross_splits(self):
        rows, where = common.verify(), {}
        for row in rows:
            for source in row["sources"]:
                self.assertEqual(where.setdefault(source, row["split"]), row["split"], source)
        # No request repeats a wording that the index itself contains.
        catalog = json.loads(common.CATALOG.read_text())
        indexed = {common.words(i) for s in catalog["servers"] for t in s["tools"] for i in t["intents"]}
        self.assertFalse([r["id"] for r in rows if common.words(r["query"]) in indexed])

    def test_t07_languages_and_hard_requests_are_separate(self):
        rows = [r for r in common.verify() if r["split"] == "validation"]
        got = evaluate.summary(evaluate.score(rows, common.rank(rows, "bm25")))["by_kind"]
        self.assertEqual(set(got), {"de", "en", "hard"})
        self.assertTrue(all(v is not None for v in got.values()))

    def test_t10_any_complete_accepted_set_counts(self):
        row = {"needs": [["a", "b"], ["c"]]}
        for shown, want in (({"c"}, True), ({"a"}, False), ({"a", "b"}, True), (set(), False)):
            self.assertEqual(evaluate.covered(row, shown), want)
        self.assertTrue(evaluate.covered({"needs": []}, set()))

    def test_t23_no_isolation_no_blind_label(self):
        self.assertEqual(report.blindness({}), "open")
        self.assertEqual(report.blindness({"isolated_host": True, "grader_hidden": True}), "open")
        self.assertEqual(report.blindness(dict.fromkeys(report.ISOLATION, True)), "blind")

    def test_t24_a_small_sample_claims_nothing(self):
        def rows(values, groups):
            return [{"id": i, "group": i % groups, "needs": True, "covered": v} for i, v in enumerate(values)]
        a, b = rows([0] * 30, 4), rows([1] * 30, 4)
        self.assertIn("too few", evaluate.verdict(evaluate.bootstrap(a, b)))
        a, b = rows([0, 1] * 15, 10), rows([1, 0] * 15, 10)
        self.assertEqual(evaluate.verdict(evaluate.bootstrap(a, b)), "unclear")
        a, b = rows([0] * 30, 10), rows([1] * 30, 10)
        self.assertEqual(evaluate.verdict(evaluate.bootstrap(a, b)), "better")


if __name__ == "__main__":
    unittest.main()
