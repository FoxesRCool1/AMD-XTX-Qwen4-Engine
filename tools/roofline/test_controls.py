"""Small synthetic comparison of distinct control cohorts."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from reports import overhead


class Controls(unittest.TestCase):
    def test_match_extended_and_off_independently(self):
        def row(stage, mode, ms, chunk=2048):
            return {
                "device": "fixture",
                "sha": "abc",
                "ctx": 524288,
                "hot": 90112,
                "batch": 2048,
                "stage": stage,
                "spec_depth": 2,
                "prompt_sha256": "prompt",
                "output_sha256": "answer",
                "chunk": chunk,
                "mode": mode,
                "prompt_ms": ms,
            }

        runs = [
            row("family", "production", 90),
            row("mixer", "extended", 30),
            row("mixer", "extended", 50),
            row("mixer", "extended", 10, 512),
            row("off", "off", 150),
            row("mixer", "span", 42),
            row("off", "trace", 135),
            row("family", "detail", 80, 512),
        ]
        overhead(runs)
        self.assertEqual(runs[5]["control_ms"], 40)
        self.assertEqual(runs[5]["controls"], 2)
        self.assertAlmostEqual(runs[5]["prompt_delta_pct"], 5)
        self.assertAlmostEqual(runs[6]["prompt_delta_pct"], -10)
        self.assertNotIn("controls", runs[-1])


if __name__ == "__main__":
    unittest.main()
