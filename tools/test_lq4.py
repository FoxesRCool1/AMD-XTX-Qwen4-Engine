"""Small CPU-only LQ4 checks. No GGUF or external tokenizer required."""

import contextlib
import io
import json
import sys
import unittest
from pathlib import Path

from compression import zstd

sys.path.insert(0, str(Path(__file__).resolve().parent))
import lq4_reference as cpu
import lq4_report
import lq4_trace as trace

D = trace.ROOT / "bench/results/lq4-xtx-20261213"


class AttributionTests(unittest.TestCase):
    def test_strict_schema(self):
        def answer(_):
            return '```json\n[{"release ID":"60670"}]\n```'

        row = cpu.parse("A 58 2 -1.5 3 -2 58 248046", "A", ["60670"], answer)
        self.assertFalse(row["valid"])
        self.assertFalse(row["exact"])
        self.assertEqual(row["text"], '[{"release ID":"60670"}]')

    def test_fenced_and_truncated(self):
        self.assertEqual(cpu.json_only('```json\n["123"]\n```'), '["123"]')
        self.assertEqual(cpu.json_only("[] trailing"), "[]")
        row = cpu.parse("A 1249 2 -1 1 -0.5 " + "1249 " * 48, "A", [], lambda _: "[]")
        self.assertEqual(row["stop"], "length")
        self.assertFalse(row["exact"])

    def test_invalid_predictions(self):
        for line in [
            "B 1249 2 -1 1 -0.5 1249 248046",
            "A 1249 2 -1 1 -0.5 1249",
            "A 1249 2 -1 1 -0.5 1249 248046 1",
            "A 1249 2 -1 1 nan 1249 248046",
            "A 1249 2 -1 1 -0.5 123 248046",
        ]:
            with self.assertRaises(ValueError):
                cpu.parse(line, "A", [], lambda _: "[]")

    def test_paired_reference(self):
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf):
            lq4_report.intervene(D / "positions.txt")
            lq4_report.reference(D)
        self.assertEqual(buf.getvalue(), (D / "summary.txt").read_text())
        self.assertTrue(
            (D / "restore.txt").read_text().endswith("verified restored first logits\n")
        )

    def test_trace_alignment(self):
        pairs = trace.rows()
        self.assertEqual(len(pairs), 200)
        buf = io.StringIO()
        with (
            contextlib.redirect_stdout(buf),
            zstd.open(D / "changes.jsonl.zst") as stream,
        ):
            trace.free(pairs)
            trace.join(stream, pairs)
        self.assertEqual(buf.getvalue(), (D / "trace.txt").read_text())
        with zstd.open(D / "changes.jsonl.zst") as stream:
            next(stream)
            with self.assertRaisesRegex(ValueError, "unmatched"):
                trace.join(stream, pairs)

    def test_delta(self):
        meta = json.loads((trace.TRACE / "manifest.json").read_bytes())[0]
        with zstd.open(trace.TRACE / "observations.jsonl.zst") as f:
            a = json.loads(next(f))
        counts = trace.delta(a, a, meta, a["pos"], 3)
        for key in ["replaced", "ranks", "scores", "mass", "hits"]:
            self.assertEqual(counts[key], 0)
        b = dict(a, layer=7)
        with self.assertRaisesRegex(ValueError, "order"):
            trace.delta(a, b, meta, a["pos"], 3)


if __name__ == "__main__":
    unittest.main()
