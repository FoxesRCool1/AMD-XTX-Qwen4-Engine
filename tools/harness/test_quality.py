"""Offline mechanical tests for the public task adapter and paired scoring."""

import gzip
import json
import runpy
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

quality = runpy.run_path(str(Path(__file__).with_name("quality.py")))


class Quality(unittest.TestCase):
    def test_prompts_and_order(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            with gzip.open(root / "humaneval.gz", "wt") as f:
                for i in range(12):
                    f.write(
                        json.dumps(
                            {
                                "task_id": i,
                                "prompt": "def f():",
                                "canonical_solution": " return 'gold'",
                                "test": "def check(f): assert f() == 'hidden'",
                                "entry_point": "f",
                            }
                        )
                        + "\n"
                    )
            tasks = [
                {
                    "task_id": i,
                    "prompt": "Define f.",
                    "code": "gold",
                    "test_imports": [],
                    "test_list": ["visible", "hidden"],
                }
                for i in range(12)
            ]
            (root / "mbpp.json").write_text(json.dumps(tasks))
            pins = {f.name: quality["checksum"](f) for f in root.iterdir()}
            with patch.dict(quality["FILES"], pins):
                cases = list(quality["cases"](root))
                self.assertEqual(len(cases), 20)
                self.assertEqual(len({t[1] for t in cases}), 20)
                self.assertEqual(cases, list(quality["cases"](root)))
                for suite, _, _, prompt, tests, _ in cases:
                    self.assertNotIn("hidden", prompt)
                    self.assertNotIn("gold", prompt)
                    self.assertIn("hidden", tests)
                    self.assertEqual("visible" in prompt, suite == "mbpp")
                for group in (cases[:10], cases[10:]):
                    self.assertEqual(sum(t[2][0] == "rust" for t in group), 5)
                (root / "mbpp.json").write_text("[]")
                with self.assertRaises(ValueError):
                    list(quality["cases"](root))

    def test_paired_results(self):
        yes = {"complete": True, "passed": True}
        no = {"complete": False, "passed": False}
        partial = {"complete": False, "passed": True}
        report = quality["summary"](
            [
                {"suite": "mbpp", "python": no, "rust": yes},
                {"suite": "mbpp", "python": yes, "rust": yes},
                {"suite": "humaneval", "python": yes, "rust": partial},
                {"suite": "humaneval", "python": no, "rust": no},
            ]
        )
        self.assertEqual(report["all"]["passed"], {"python": 2, "rust": 3, "wins": 1, "losses": 0})
        self.assertEqual(report["all"]["complete"], {"python": 2, "rust": 2, "wins": 1, "losses": 1})
        self.assertEqual(report["mbpp"]["pairs"], 2)
        self.assertEqual(report["humaneval"]["complete"]["losses"], 1)
        with self.assertRaises(KeyError):
            quality["summary"]([{"suite": "mbpp", "rust": yes}])

    def test_wait_for_release(self):
        # A transient dip below threshold must not admit another model.
        usage = ["0"] * 7 + [str(3 * 2**30)] + ["0"] * 8
        with patch.object(Path, "read_text", side_effect=usage), patch("time.sleep") as sleep:
            quality["wait_for_release"]()
            self.assertEqual(sleep.call_count, len(usage))
        with patch("time.monotonic", side_effect=[0, 31]), self.assertRaises(RuntimeError):
            quality["wait_for_release"]()

    def test_checkpoint_covers_code_and_metrics(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)
            for name in ("solution.py", "record.json"):
                (path / name).write_bytes(b"before")
            original = quality["checkpoint"](path)
            for name in ("solution.py", "record.json"):
                (path / name).write_bytes(b"changed")
                self.assertNotEqual(original, quality["checkpoint"](path))
                (path / name).write_bytes(b"before")
