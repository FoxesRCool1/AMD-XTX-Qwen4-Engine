"""Real-process checks in private directories, without model or GPU."""

import fcntl
import json
import mmap
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

BIN = Path(os.environ.get("BIN", "target/release")).resolve()
CLI = BIN / "amd-engine"
SERVER = BIN / "amd-engine-server"


class Offline(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.env = {
            "PATH": os.environ["PATH"],
            "HOME": str(self.root),
            "AMD_AGENT_HOME": str(self.root / "agent"),
            "TMPDIR": str(self.root),
        }

    def invoke(self, *args, success=True):
        p = subprocess.run(
            args,
            check=False,
            cwd=self.root,
            env=self.env,
            text=True,
            capture_output=True,
            timeout=15,
        )
        self.assertEqual(p.returncode == 0, success, p.stderr)
        return p.stdout if success else p.stderr

    def test_missing_shard(self):
        first = self.root / "gültig 你好-00001-of-00002.gguf"
        first.touch()
        self.env["AMD_ENGINE_MODEL"] = str(self.root / "elsewhere.gguf")
        for cmd in [
            (CLI, "--model", first, "info"),
            (SERVER, "--model", first, "--print-config"),
        ]:
            error = self.invoke(*cmd, success=False)
            self.assertIn("gültig 你好-00002-of-00002.gguf", error)
            self.assertIn("beside", error)
            self.assertNotIn("elsewhere", error)

    def test_network_and_subprocess_policy(self):
        err = self.invoke(
            SERVER, "--offline", "--host", "example.invalid", success=False
        )
        self.assertIn("loopback", err)
        for args in [
            ("run", "--task-pipe"),
            ("check", "--check", "python"),
            ("chat",),
            ("run", "--attach", "doc.pdf"),
            ("btw", "--reference", "Did you test it?"),
        ]:
            self.assertIn(
                "offline", self.invoke(CLI, "agent", *args, "--offline", success=False)
            )
        self.assertFalse((self.root / "agent").exists())

    def test_real_cache_ownership_and_recovery(self):
        work = self.root / "project"
        work.mkdir()
        (work / "source.py").write_text("answer = 42")
        replay = self.root / "replay"
        tool = {
            "id": "a",
            "function": {
                "name": "read_range",
                "arguments": json.dumps({"path": "source.py"}),
            },
        }
        replay.write_text(
            json.dumps(
                [
                    {
                        "choices": [
                            {
                                "message": {"tool_calls": [tool]},
                                "finish_reason": "tool_calls",
                            }
                        ],
                        "usage": {"completion_tokens": 5},
                    },
                    {
                        "choices": [
                            {"message": {"content": "done"}, "finish_reason": "stop"}
                        ],
                        "usage": {"completion_tokens": 1},
                    },
                ]
            )
        )
        agent = (
            CLI,
            "agent",
            "run",
            "--workspace",
            work,
            "--json",
            "--replay",
            replay,
            "--attach",
            work / "source.py",
            "inspect",
        )
        self.invoke(*agent)
        cache = next(self.root.rglob("read-cache"))
        (memo,) = cache.iterdir()
        session = cache.parent
        snap = session / "native.ckpt"
        snap.write_bytes(b"persistent")
        outside = self.root / "user-file"
        outside.write_bytes(b"user")
        (cache / ("1" * 64)).symlink_to(outside)
        (cache / ("2" * 64)).write_bytes(b"unknown")
        (cache / ".amd-part-x").write_bytes(b"unknown")
        (session.parent / "other").symlink_to(session, target_is_directory=True)
        args = (CLI, "cache", "clean")

        def snapshot():
            return {
                p: (p.stat().st_mtime_ns, p.read_bytes())
                for p in self.root.rglob("*")
                if p.is_file()
            }

        before = snapshot()
        report = json.loads(self.invoke(*args, "--dry-run", "--json"))
        self.assertGreater(report["reclaimable_bytes"], 0, report)
        self.assertIn("attachment", {v["kind"] for v in report["items"]})
        self.assertEqual(before, snapshot())
        with (session / "writer").open() as writer:
            fcntl.flock(writer, fcntl.LOCK_EX)
            self.invoke(*args, "--apply")
            self.assertEqual(before, snapshot())
        with memo.open() as f:
            self.invoke(*args, "--apply")
            self.assertTrue(memo.exists())
            kwargs = {"trackfd": False} if sys.version_info >= (3, 13) else {}
            mapping = mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ, **kwargs)
        with mapping:
            self.invoke(*args, "--apply")
            self.assertEqual(memo.read_bytes(), mapping[:])
        link = self.root / "other-name"
        os.link(memo, link)
        self.assertEqual(
            json.loads(self.invoke(*args, "--json"))["reclaimable_bytes"], 0
        )
        self.invoke(*args, "--apply")
        self.assertTrue(memo.samefile(link))
        link.unlink()
        with subprocess.Popen(
            [*args, "--apply", "--json"],
            env=self.env,
            cwd=self.root,
            stdout=subprocess.PIPE,
        ) as other:
            first = json.loads(self.invoke(*args, "--apply", "--json"))
            second = json.loads(other.communicate(timeout=10)[0])
            self.assertEqual(other.returncode, 0)
        self.assertEqual(
            first["removed_bytes"] + second["removed_bytes"],
            report["reclaimable_bytes"],
        )
        before.pop(memo)
        self.assertEqual(before, snapshot())
        self.assertEqual(
            json.loads(self.invoke(*args, "--apply", "--json"))["removed_bytes"], 0
        )
        self.invoke(*agent)
        self.assertTrue(memo.is_file())

        # Exercise the next writer and the explicit cleanup boundary using
        # the same marker as the SIGKILL fixture in artifact/tests/recovery.
        part = cache / ".amd-part-123-456-7"
        part.touch(mode=0o600)
        part.write_bytes(b"unfinished")
        key = "user.amd_engine.v1"
        value = (
            f"{part.stat().st_dev}:{part.stat().st_ino}:partial:{part.name}".encode()
        )
        os.setxattr(part, key, value)
        copied = cache / ".amd-part-123-456-8"
        copied.touch(mode=0o600)
        os.setxattr(copied, key, value)
        restart = subprocess.run(
            agent,
            check=True,
            cwd=self.root,
            env=self.env,
            capture_output=True,
            timeout=15,
        )
        self.assertIn(b"interrupted write found", restart.stderr)
        self.assertEqual(part.read_bytes(), b"unfinished")
        self.invoke(*args, "--apply")
        self.assertFalse(part.exists())
        self.assertTrue(copied.exists())
        self.assertEqual(snap.read_bytes(), b"persistent")

    def test_empty_storage(self):
        for args in [
            ("cache", "list"),
            ("storage",),
            ("doctor",),
            ("cache", "clean", "--dry-run"),
        ]:
            report = json.loads(self.invoke(CLI, *args, "--json"))
            self.assertEqual(report["schema"], 1)
            self.assertEqual(report["reclaimable_bytes"], 0)
            self.assertFalse(list(self.root.iterdir()))


if __name__ == "__main__":
    unittest.main()
