"""Offline checks for the LQ2 evidence and comparator. No GGUF or dependencies."""

import json
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import lq2
from lq2_cases import FROZEN, SPLITS, agents, suite
from lq2_reference import EVIDENCE, wire


class Audit(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.rows = [
            json.loads(line)
            for line in (EVIDENCE / "cases.jsonl").read_bytes().splitlines()
        ]
        cls.probes = {
            r["name"]: r
            for r in cls.rows
            if r["group"] not in SPLITS and r["group"] != "agent"
        }

    def test_summary(self):
        saved = json.loads((EVIDENCE / "summary.json").read_bytes())
        saved.pop("embedded_sha256")
        self.assertEqual(saved, lq2.summarize(self.rows))
        for row in self.probes.values():
            self.assertEqual(row["request"], suite.sha(wire(row["body"])))
            self.assertEqual(row["token_at"] is not None, "reference_ids" in row)
            self.assertEqual(row["byte_at"] is not None, "reference_bytes" in row)

    def test_complete_replay(self):
        for split, size in SPLITS.items():
            frozen = json.loads((FROZEN / f"{split}.json").read_bytes())
            inputs = [r for g in frozen["archives"] for r in g["cases"]]
            measured = [r for r in self.rows if r["group"] == split]
            self.assertEqual(len(measured), size)
            for original, row in zip(inputs, measured, strict=True):
                self.assertEqual(row["name"], original["case"])
                for key in ("request", "ids", "tokens", "rendered"):
                    self.assertEqual(row[key], original[key])
                self.assertIsNone(row["byte_at"])
                self.assertIsNone(row["token_at"])
                self.assertGreater(row["span_hits"], 0)

    def test_baseline_failures(self):
        example = self.probes["readme"]
        self.assertIsNone(example["byte_at"])
        self.assertEqual(example["token_at"], 27)
        self.assertEqual(
            [x[:2] for x in example["token_diff"]], [[220, 248068], [361, 26003]]
        )
        for i in (512, 1024, 2048):
            for j in (i - 1, i, i + 1):
                self.assertEqual(self.probes[f"edge-{j}"]["token_at"], j)
        for size in ("short", "long"):
            a, b = (self.probes[f"{size}-{s}"] for s in ("joined", "split"))
            self.assertEqual(a["rendered"], b["rendered"])
            self.assertEqual(a["ids"], b["ids"])
            self.assertNotEqual(a["ids"], b["reference_ids"])
        self.assertGreater(self.probes["long-split"]["previous_hits"], 0)

    def test_agent_edits(self):
        rows = [r for r in self.rows if r["group"] == "agent"]
        for (_, name, body, _), row, count in zip(
            agents(), rows, (3, 4, 1), strict=True
        ):
            self.assertEqual(name, row["name"])
            self.assertEqual(suite.sha(wire(body)), row["request"])
            self.assertEqual(len(row["edits"]), count)
            self.assertTrue(row["flat_worker"])
            self.assertTrue(row["segmented"])
            self.assertIsNone(row["byte_at"])
            for edit in row["edits"]:
                self.assertIn(
                    (edit["worker"], edit["native"]),
                    [([1721], [29, 27]), ([271], [198, 198])],
                )

    def test_incomplete_capture(self):
        with self.assertRaises(ValueError):
            lq2.summarize(self.rows[:-1])
        with self.assertRaises(ValueError):
            lq2.summarize([self.rows[1], *self.rows[1:]])

    def test_offsets(self):
        self.assertIsNone(lq2.first([5, 6], [5, 6]))
        self.assertEqual(lq2.first([5], [5, 6]), 1)
        self.assertEqual(lq2.first([8, 6], [7, 6]), 0)
        self.assertEqual(lq2.first("éa".encode(), "éb".encode()), 2)

    def test_independent_comparisons(self):
        request = {"name": "sample", "body": {}, "segments": [["x", False]]}
        native = {
            "group": "sample",
            "name": "sample",
            "ids": [11],
            "flat_hash": suite.ids_hash([12]),
        }
        captured = {
            "name": "sample",
            "rendered": "x",
            "worker": [12],
            "segmented": [11],
            "whole": True,
            "compat": True,
            "previous_hits": 0,
            "span_hits": 0,
            "ple": [0, 0],
        }
        row = lq2.measure(request, native, captured)
        self.assertIsNone(row["byte_at"])
        self.assertEqual(row["token_at"], 0)
        self.assertTrue(row["segmented"])
        self.assertFalse(row["flat_native"])
        captured.update(rendered="y", segmented=[13])
        row = lq2.measure(request, native, captured)
        self.assertEqual(row["byte_at"], 0)
        self.assertFalse(row["segmented"])
        captured["name"] = "other"
        with self.assertRaises(ValueError):
            lq2.measure(request, native, captured)


if __name__ == "__main__":
    unittest.main()
