"""Small CPU-only checks for LQ3. No weights or external packages required."""

import json
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import lq3_inputs
from lq2_cases import ROOT
from lq3_compare import paired
from lq3_report import phase, validate

BASE = ROOT / "bench/results/lq3-xtx-20261213"


class TraceTests(unittest.TestCase):
    def setUp(self):
        self.meta = {
            "case": "example",
            "evidence": [[0, 2]],
            "decoys": [[2048, 2050]],
            "values": [[1, 2]],
        }
        self.row = {
            "case": "example",
            "pos": 4096,
            "layer": 3,
            "sel_delta": [0] + [1] * 511,
            "ties": 2,
            "cutoff": 2.0,
            "blocks": [[0, 512, 2.0, True], [512, 513, 2.0, False]],
            "mass": [[0.5] * 16, [0.0] * 16, [0.25] * 16],
        }

    def check(self):
        return validate(self.row, self.meta, 4096, 3)

    def test_tied_cutoff(self):
        self.assertEqual(
            self.check(),
            [(512, 512, 0.5, 0.5), (513, 513, 0, 0), (512, 512, 0.25, 0.25)],
        )

    def test_excluded_mass(self):
        self.row["mass"][1][0] = 1e-10
        with self.assertRaises(ValueError):
            self.check()

    def test_misreported_rank(self):
        self.row["blocks"][0][1] = 513
        with self.assertRaises(ValueError):
            self.check()

    def test_nonascending(self):
        self.row["sel_delta"][2] = 0
        with self.assertRaises(ValueError):
            self.check()

    def test_value_inside_record(self):
        text = b"abc abc"
        one = {"answers": ["abc"], "evidence": [[2, 4]]}
        self.assertEqual(lq3_inputs.value_spans(one, text, [0, 3, 4, 5, 7]), [[2, 4]])
        one["evidence"].append([0, 1])
        with self.assertRaises(ValueError):
            lq3_inputs.value_spans(one, text, [0, 3, 4, 5, 7])

    def test_pairs_and_windows(self):
        matches, outcomes = lq3_inputs.matched()
        cases = json.loads((BASE / "manifest.json").read_bytes())
        self.assertEqual(len(matches), 48)
        self.assertEqual(len(cases), 48)
        for m in cases:
            self.assertEqual(m["pair"], matches[m["case"]])
            self.assertEqual(m["exact"], outcomes[m["case"]])
            self.assertEqual(phase(m, m["q0"]), "question")
            self.assertEqual(phase(m, m["q1"]), "suffix")
            self.assertEqual(phase(m, m["tokens"] - 1), "open")
            self.assertEqual(phase(m, m["tokens"]), "answer")
            self.assertEqual(len(m["values"]), len(m["answers"]))
            for a, b in m["values"]:
                self.assertTrue(any(x <= a < b <= y for x, y in m["evidence"]))

    def test_sign_test(self):
        a, b = ([{"case": i, "exact": v} for i in range(6)] for v in (False, True))
        self.assertEqual(paired(a, b), (0, 6, 6, 0, 0.03125))
        self.assertEqual(paired(a, a)[-1], 1.0)
        with self.assertRaises(ValueError):
            paired(a, b[:-1])


if __name__ == "__main__":
    unittest.main()
