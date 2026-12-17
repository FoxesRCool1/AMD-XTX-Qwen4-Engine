"""Mechanical pipe contract only. No inference, task images or external data."""

import os
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from adapters import live


class RustAdapter(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.binary = self.root / "agent"
        context = patch.dict(
            os.environ, {"AMD_AGENT_BINARY": str(self.binary), "CANARY": "hidden"}
        )
        context.start()
        self.addCleanup(context.stop)
        self.limits = {
            "generated": 30,
            "seconds": 5,
            "rounds": 2,
            "call": 25,
            "tool_bytes": 64,
        }

    def fixture(self, body):
        self.binary.write_text(
            """#!/usr/bin/python3
import json, os, sys, time
from pathlib import Path
assert os.environ.get("CANARY") is None
assert not list(Path.cwd().iterdir())
assert Path(os.environ["AMD_AGENT_HOME"]).is_dir()
assert "--task-pipe" in sys.argv
assert sys.argv[-2:] == ["--", "--input"]
"""
            + body
        )
        self.binary.chmod(0o700)

    def test_isolated_capability(self):
        self.fixture(
            """
print(json.dumps({"tool":"read","args":{"path":"sample.py"},"id":"first"}),flush=True)
reply=json.loads(input())
assert reply == {"id":"first","exit":0,"output":"example"}
print(json.dumps({"data":{"status":{"counters":{"generated":9}}}}))
"""
        )

        def execute(tool, args, timeout, size):
            self.assertEqual((tool, args, size), ("read", {"path": "sample.py"}, 64))
            self.assertLessEqual(timeout, 5)
            return 0, "example"

        result = live.rollout("--input", execute, "high", 11, self.limits)
        self.assertEqual(result["generated"], 9)
        self.assertEqual(result["stop"], "complete")
        self.assertNotIn("example", str(result))

    def test_deadline(self):
        self.fixture("time.sleep(30)\n")
        self.limits["seconds"] = 1
        result = live.rollout("--input", None, "high", 11, self.limits)
        self.assertEqual(result["stop"], "timeout")
        self.assertIsNone(result["generated"])
        self.assertNotEqual(result["exit"], 0)
