import subprocess
import tempfile
import unittest
from concurrent.futures import CancelledError
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

from swarm_cases import run
from swarm_history import CASES, FILE, ROOT, TEST, Snapshot


class TestPinnedCases(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        for case in CASES.values():
            if subprocess.run(
                ["git", "cat-file", "-e", f"{case.revision}:{FILE}"],
                cwd=ROOT,
                capture_output=True,
                check=False,
            ).returncode:
                raise unittest.SkipTest(
                    "Historical replay requires private source revisions"
                )

    def snapshot(self, name):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        return Snapshot(name, Path(tmp.name))

    def test_choices(self):
        for name, edit, probe in [("context", 1, 1), ("projector", 2, 0)]:
            work = self.snapshot(name)
            for role, choice in (("A", edit), ("B", probe)):
                for i in range(3):
                    self.assertEqual(work.stage(role, i, i + 1, work.base), i == choice)
                self.assertTrue(work.stage(role, choice, 4, work.base))
                self.assertTrue(work.stage(role, choice, 4, work.base))
            diff = work.merge(edit, probe, work.base)
            self.assertIn(work.case.edits[edit], diff)
            self.assertEqual((work.root / "source" / FILE).read_text(), work.original)
            self.assertFalse((work.root / "source" / TEST).exists())
            with self.assertRaises(AssertionError):
                work.merge(edit, probe, work.base)

    def test_stale(self):
        work = self.snapshot("context")
        with self.assertRaises(AssertionError):
            work.stage("A", 1, 1, "other")
        self.assertTrue(work.stage("B", 1, 1, work.base))
        (work.root / "B" / TEST).write_text("changed")
        with self.assertRaises(AssertionError):
            work.stage("B", 1, 1, work.base)
        with self.assertRaises(AssertionError):
            work.stage("A", "code", 1, work.base)

    def test_tool_cancel_after_write(self):
        work = self.snapshot("context")
        self.assertTrue(work.stage("B", 1, 1, work.base))
        # A has written its private file when the test tool is interrupted.
        with (
            patch.object(work, "evaluate", side_effect=CancelledError),
            self.assertRaises(CancelledError),
        ):
            work.stage("A", 1, 1, work.base)
        self.assertEqual(len(work.calls), 1)
        with self.assertRaisesRegex(AssertionError, "branch conflict"):
            work.stage("A", 1, 2, work.base)
        with self.assertRaisesRegex(AssertionError, "branch changed"):
            work.merge(1, 1, work.base)
        for role in ("source", "merge", "B"):
            self.assertEqual(work.state(work.root / role), work.versions[role])
        self.assertTrue(work.stage("B", 1, 1, work.base))

    def test_graph(self):
        workflow = self.snapshot("projector")
        queue = iter(
            [
                '{"function":"read"}',
                '{"choice":0}',
                '{"choice":0}',
                '{"choice":2}',
                '{"approve":true}',
                '{"accept":true}',
            ]
        )

        def ask(c, b, ids):
            return {"content": next(queue), "role": "assistant"}, {
                "timings": {"predicted_n": 7, "prompt_n": 1}
            }

        with (
            patch("swarm_cases.render", return_value=[1]),
            patch("swarm_cases.report") as log,
            patch("swarm_cases.stream", ask),
        ):
            client = SimpleNamespace(
                meta={"seq_ctx": 65536}, model="model", drained=dict
            )
            self.assertTrue(run(client, workflow, "serial", 13))
            self.assertEqual(len(workflow.calls), 3)
            self.assertEqual(log.call_args_list[-1].kwargs["generated"], 42)
