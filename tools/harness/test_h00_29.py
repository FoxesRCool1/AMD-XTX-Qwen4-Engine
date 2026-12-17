"""Small offline negative controls. Does not require the private models or bank."""

import unittest
from collections import Counter
from itertools import product
from unittest.mock import patch

from h00_29_measure import BUILDS, PATHS, SIZES, order
from h00_29_report import pins, side
from h00_29_stats import bootstrap, quality, reference, warm
from h00_29_tasks import Case, grade, internal
from h20_probe import measure_prefix


class Acceptance(unittest.TestCase):
    def test_internal(self):
        cases = list(internal())
        self.assertEqual(len({t.prompt for t in cases}), 60)
        self.assertEqual(list(Counter(t.group for t in cases).values()), [12] * 5)
        for t in cases:
            self.assertTrue(grade(t, t.answer))
            self.assertFalse(grade(t, ""))
            if t.group == "retrieval":
                self.assertIn(t.key.partition("-")[2] + "=" + t.answer, t.prompt)
            if t.group == "sources":
                value, citation = t.answer.split()
                self.assertIn(
                    citation
                    + " "
                    + t.key.partition("-")[2]
                    + " v2 code "
                    + value
                    + ".",
                    t.prompt,
                )

    def test_empty(self):
        with self.assertRaises(ValueError):
            list(warm([]))
        self.assertEqual(side([])["missing_count"], 3710)
        self.assertFalse(side([])["passed"])

    def test_prefix_does_not_invent_main_progress(self):
        row = {"size": 6}
        usage = {"input": 7, "cached": 3, "h20": {"main_end": 8}}
        with patch("h20_probe.tokens", side_effect=[list(range(6)), list(range(7))]):
            measure_prefix(0, row, {}, {}, usage)
        self.assertIsNone(row["main_progress"])
        self.assertIsNone(row["copied_bytes"])
        self.assertEqual(row["old_replayed"], 3)
        self.assertEqual(row["new_tokens"], 1)
        self.assertNotIn("isolated", row)

    def test_pin_grid(self):
        rows = [
            {
                "size": n,
                "stage": s,
                "trigger": f"PROBE-{i:02}",
                "seed": 11,
                "fixture": False,
                "visible": True,
                "raw_exact": True,
                "reduction": [300, 200],
            }
            for n, s, i in product(SIZES, range(6), range(20))
        ]
        self.assertFalse(pins(rows))
        rows[0]["raw_exact"] = False
        self.assertEqual(pins(rows), [rows[0]])
        rows[0]["fixture"] = True
        with self.assertRaises(ValueError):
            pins(rows)
        rows[0] = rows[1]
        with self.assertRaises(ValueError):
            pins(rows)

    def test_interleaving(self):
        for i in range(-6, 30, 2):
            self.assertEqual(order(i), order(i + 1)[::-1])
            self.assertCountEqual(PATHS, order(i))
        self.assertEqual(bootstrap([2] * 30), [2] * 3)

    def test_cache_and_output_mismatch(self):
        rows = []
        for n, i in product(SIZES, range(-6, 30)):
            cold = i == -6
            for j, arm in enumerate(order(i)):
                rows.append(
                    {
                        "size": n,
                        "arm": arm,
                        "position": j,
                        "seed": 1 + i % 5,
                        "index": i,
                        "case": "cold" if cold else "warm",
                        "tokens": n,
                        "prompt_n": n if cold else 1,
                        "cache_n": 0 if cold else n - 1,
                        "predicted_n": 10,
                        "predicted_ms": 10,
                        "prompt_ms": 1,
                        "wall_ms": 15,
                        "clock": "high",
                        "status": "PASS",
                        "finish": "stop",
                        "prompt": "aa",
                        "result": "bb",
                        "build": BUILDS.get(arm, BUILDS["C"]),
                    }
                )
        with patch("h00_29_stats.bootstrap", return_value=[0, 0, 0]):
            self.assertEqual(next(warm(rows))["status"], "PASS")
            rows[1]["result"] = "cc"
            self.assertEqual(next(warm(rows))["status"], "FAIL")
            rows[1]["result"] = "bb"
            rows[7]["cache_n"] = 0
            self.assertEqual(next(warm(rows))["status"], "FAIL")
            with self.assertRaises(ValueError):
                next(warm(rows[:-1]))

    def test_endpoint_identity(self):
        old = {
            "shards": [{"sha256": "weights"}, {"sha256": "file"}],
            "chat_template_sha256": "template",
            "ngram": {"row_bytes": 72},
        }
        expanded = old | {
            "ngram": {
                "row_bytes": 72,
                "primary_sha256": "weights",
                "file_sha256": "file",
                "template_sha256": "template",
                "payload_sha256": "table",
            }
        }
        engine = {
            "mtp_block": "update of 2026-12-07",
            "kv": "q8_0",
            "seq_ctx": 131072,
            "kv_hot": 131072,
            "seqs": 1,
            "spec_depth": 2,
            "prefill_chunk_tokens": 2048,
        }
        env = {
            "type": "env",
            "model": old,
            "system": "XTX",
            "run": {
                "n": 512,
                "sampling": {"temperature": 1},
                "workloads": ["long128k"],
                "server": {"entry": {"meta": {"engine": engine}}},
            },
        }
        rows = [
            {
                "type": "row",
                "prompt": "long128k",
                "seed": i,
                "prompt_n": 127998,
                "predicted_n": 512,
                "finish_reason": "length",
                "text_hash": str(i),
                "cache_n": 0,
                "gpu": {"power_level": "high"},
                "tok_s": 20,
            }
            for i in range(1, 6)
        ]
        ref = [env, *rows]
        run = [dict(env, model=expanded), *rows]
        self.assertFalse(reference(run, ref, "table")["mismatch"])
        with self.assertRaises(ValueError):
            reference(run, ref, "other")
        with self.assertRaises(ValueError):
            reference(run[:-1], ref, "table")
        run[3] = dict(run[3], cache_n=1)
        run[5] = dict(run[5], text_hash="changed")
        self.assertEqual(reference(run, ref, "table")["mismatch"], [3, 5])

    def test_quality_keeps_failed_trials(self):
        case = Case("q", "edit", "question", "answer")
        record = {
            **case.record(),
            "arm": "C",
            "build": BUILDS["C"],
            "seed": 11,
            "seconds": 30,
            "token_cap": 96,
            "tool_calls": 0,
            "tool_errors": 0,
            "requests": 1,
            "wall_ms": 5,
            "status": "PASS",
            "reason": "",
        }
        other = dict(record, arm="D", token_cap=64, status="FAIL", reason="wrong")
        with (
            patch("h00_29_stats.internal", return_value=[case]),
            patch("h00_29_stats.external", return_value=[]),
        ):
            row = next(quality([record], [other]))
            self.assertEqual(row["only_c"], 1)
            self.assertEqual(row["difference_pp"], [-100] * 3)
            with self.assertRaises(ValueError):
                next(quality([record], [dict(other, case="changed")]))


if __name__ == "__main__":
    unittest.main()
