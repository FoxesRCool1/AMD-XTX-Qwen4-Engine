"""Technical checks only. These fixtures are never used as performance or quality labels."""

import copy
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import agent
import numpy as np
from collect import encode
from common import config, digest, load, sha, write
from evaluate import paired
from evidence import record, snapshot, status
from model import linear, transform
from train import bundle, install


class Evidence(unittest.TestCase):
    def setUp(self):
        root = tempfile.TemporaryDirectory()
        self.addCleanup(root.cleanup)
        self.root = Path(root.name)
        self.repo = self.root / "project"
        self.repo.mkdir()
        (self.repo / "src").mkdir()
        (self.repo / "src" / "file").write_text("a")
        for args in (
            ["init", "-b", "main"],
            ["add", "."],
            ["-c", "user.name=fixture", "-c", "user.email=test@localhost", "commit", "-m", "fixture"],
        ):
            subprocess.run(["git", "-C", self.repo, *args], capture_output=True, check=True)
        self.state = self.capture()
        self.row = record(
            self.root, self.state, "session", "cargo test", "unit tests", "passed", 123, "r1"
        )

    def capture(self):
        return snapshot(self.repo, "lib", ["src"], "cpu")

    def answer(self, msg="does it work now?", **updates):
        opts = {
            "state": self.capture(),
            "session": "session",
            "records": [self.row],
            "native": True,
            "trusted": True,
        }
        return status(msg, **(opts | updates))["action"]

    def test_revision(self):
        self.assertEqual(self.answer(), "fact")
        self.assertEqual(self.answer(session="other"), "unknown")
        self.assertEqual(self.answer(trusted=False), "baseline")
        self.assertEqual(self.answer(native=False), "baseline")
        self.assertEqual(self.answer(state=dict(self.state, branch="fork")), "unknown")
        self.assertEqual(self.answer(state=dict(self.state, project="other")), "unknown")
        self.assertEqual(self.answer(state=dict(self.state, commit="old")), "unknown")
        self.assertEqual(self.answer(records=[dict(self.row, kind="build")]), "unknown")
        self.assertEqual(
            self.answer(records=[self.row, dict(self.row, completed=124, result="cancelled")]), "unknown"
        )
        self.assertEqual(self.answer(records=[self.row, dict(self.row, result="failed")]), "unknown")
        self.assertEqual(self.answer(records=[dict(self.row, run_id=None)]), "unknown")
        (self.repo / "src" / "untracked").write_text("b")
        self.assertEqual(self.answer(), "unknown")
        self.assertEqual(self.answer("Hast du es getestet?"), "fact")
        self.assertEqual(self.answer("Teste es nochmal!"), "execute")
        self.assertEqual(self.answer("Did you test it? Do it again."), "baseline")
        self.assertEqual(self.answer("Hast du es nicht getestet?"), "baseline")

    def test_dirty_and_restore(self):
        file = self.repo / "src" / "file"
        file.write_text("changed")
        self.assertEqual(self.answer("Funktioniert es jetzt?"), "unknown")
        file.write_text("a")
        self.assertEqual(self.answer(), "fact")


class Models(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.bundle = self.root / "source"
        self.cfg = config()
        p = {"arms": ["off", "low", "high"], "cfg": self.cfg}
        stats = {"median": np.zeros(32), "mean": np.zeros(32), "scale": np.ones(32)}
        bundle(self.bundle, "ngram", [np.zeros((6, 545))], stats, p)

    def test_corruption(self):
        m = self.bundle / "manifest.json"
        meta = load(m)
        for key, new in [
            ("schema", "0" * 64),
            ("template", "1" * 64),
            ("actions", ["high", "off", "low"]),
            ("dtype", "F64"),
            ("median", []),
            ("weights", ""),
            ("approved", ["off"]),
        ]:
            write(m, meta | {key: new})
            with self.assertRaises(subprocess.CalledProcessError):
                encode(self.cfg, [{"text": "a"}], bundle=self.bundle)
        w = self.bundle / "weights.bin"
        raw = w.read_bytes()
        for bad in [raw[:-1], raw + b"0", np.float32(np.nan).tobytes() + raw[4:]]:
            write(w, bad)
            write(m, meta | {"weights": sha(bad)})
            with self.assertRaises(subprocess.CalledProcessError):
                encode(self.cfg, [{}], bundle=self.bundle)
        write(m, b" " * 32769)
        with self.assertRaises(subprocess.CalledProcessError):
            encode(self.cfg, [{}], bundle=self.bundle)

    def test_rollback(self):
        dest = self.root / "current"
        install(self.bundle, dest, self.cfg)
        first = dest.resolve()
        install(self.bundle, dest, self.cfg)
        self.assertEqual((self.root / "current.previous").resolve(), first)
        current = dest.resolve()
        write(self.bundle / "manifest.json", {})
        with self.assertRaises(subprocess.CalledProcessError):
            install(self.bundle, dest, self.cfg)
        self.assertEqual(current, dest.resolve())

    def test_leakage(self):
        for key in ("seed", "id", "reward", "resolved", "repo", "patch", "test_patch"):
            with self.assertRaises(subprocess.CalledProcessError):
                encode(self.cfg, [{"text": "a", key: 7}], "ngram")
        a = {"text": "test A", "previous": "one"}
        b = {"text": "test B"}
        x = encode(self.cfg, [a, b], "ngram", self.bundle)
        y = encode(self.cfg, [b, a], "ngram", self.bundle)
        self.assertEqual(digest(x), digest(y[::-1]))
        mask = np.array([True, True, False])
        v = np.zeros((3, 544))
        v[0, 512] = np.nan
        v[2, 512] = 300
        t, s = transform(v, mask)
        self.assertEqual(s["median"][0], 0)
        self.assertEqual(t[0, 512], 0)
        w, flat = linear(t, np.ones((3, 1)), np.ones((3, 1)), mask, 0.1)
        self.assertEqual(flat, [0])
        self.assertTrue(np.isfinite(w[0]).all())
        with self.assertRaises(ValueError):
            paired([])
        self.assertIsNone(paired([("g", 1, 1)])["interval"])


class Loop(unittest.TestCase):
    def test_tool_only_and_complete(self):
        call = {"id": "id", "function": {"name": "read", "arguments": '{"path":"file"}'}}
        results = [
            ({"content": None, "tool_calls": [call, copy.deepcopy(call)]}, "tool_calls"),
            ({"content": "verified"}, "stop"),
        ]
        seen = []

        def chat(url, req, deadline):
            seen.append(copy.deepcopy(req))
            return *results.pop(0), {"predicted_n": 1, "cache_n": 0}

        with patch.object(agent, "chat", chat):
            data = agent.solve("fixture", "off", 11, config()["limits"], "", lambda *a: (0, ""))
        self.assertEqual(data["stop"], "complete")
        self.assertEqual(len(data["tools"]), 2)
        self.assertEqual(len(seen[1]["messages"]), 5)
        for req in seen:
            self.assertFalse(req["chat_template_kwargs"]["enable_thinking"])

    def test_empty_and_malformed(self):
        for msg in [
            {"content": ""},
            {"tool_calls": [{"function": {"name": "read", "arguments": "{"}}]},
        ]:
            with patch.object(
                agent, "chat", return_value=(msg, "tool_calls", {"predicted_n": 1, "cache_n": 0})
            ):
                data = agent.solve("fixture", "high", 11, config()["limits"], "", None)
            self.assertNotEqual(data["stop"], "complete")
