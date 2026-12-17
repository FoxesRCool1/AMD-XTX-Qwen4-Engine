"""Fresh Python checks can prepare the interpreter but must wait for tool dispatch."""

import json
import os
import sqlite3
import time
import unittest
from contextlib import closing, contextmanager
from pathlib import Path

from h00_effects_trust import Chat
from h00_lab import Lab, descendants
from h00_server import Hold, server
from h00_sessions import call

CLI = Path(os.environ.get("HARNESS_CLI", "target/release/crimson")).resolve()
PROBE = """import os, sys, unittest
from pathlib import Path
assert os.getcwd() == '/work'
assert 'PYTHONPATH' not in os.environ
assert '/tmp' not in sys.path
assert not list(Path('/tmp').iterdir())
class Case(unittest.TestCase):
    def test_isolated(self):
        self.assertEqual(os.read(0, 1), b'')
        self.assertEqual(sys.argv[1:], ['discover', '-v'])
        Path('/tmp/check').touch()
        with self.assertRaises(OSError):
            Path('/work/forbidden').write_text('no')
        print('fresh')
"""


@contextmanager
def closing_server(http):
    try:
        yield
    finally:
        http.shutdown()
        http.server_close()


@contextmanager
def chat_session(lab, replies, *options):
    http = server(list(replies), [])
    with closing_server(http):
        chat = Chat(lab, CLI, http, *options, watched=False)
        try:
            yield chat, http
        finally:
            for reply in replies:
                if isinstance(reply, Hold):
                    reply.release.set()
            chat.end()
            chat.proc.stdout.close()
            chat.proc.stderr.close()


@unittest.skipIf(os.getenv("CLI_HTTP_ONLY"), "requires local Bubblewrap")
class Prepare(unittest.TestCase):
    def test_ready_waits_and_is_consumed_once(self):
        with Lab() as lab:
            lab.env["AMD_AGENT_PREPARE_PYTHON"] = "1"
            (lab.project / "test_case.py").write_text(PROBE)
            held = Hold([call("run_check")])
            with chat_session(
                lab, [held, "OK.", [call("run_check")], "OK."], "--check", "python"
            ) as (chat, http):
                chat.proc.stdin.write("Check it.\n")
                chat.proc.stdin.flush()
                self.assertTrue(held.entered.wait(5))
                limit = time.monotonic() + 2
                while time.monotonic() < limit:
                    ready = [
                        pid
                        for pid, cmd in descendants(chat.proc.pid).items()
                        if cmd.startswith("/usr/bin/python3 -B -m unittest")
                    ]
                    if ready:
                        break
                    time.sleep(0.01)
                self.assertEqual(len(ready), 1)
                time.sleep(0.12)
                self.assertIn(ready[0], descendants(chat.proc.pid))
                held.release.set()
                first = json.loads(chat.proc.stdout.readline())["data"]
                second = chat("Check again.")
                for report in (first, second):
                    check = report["status"]["check"]
                    self.assertTrue(check["passed"], check["tail"])
                    self.assertEqual(check["tail"].count("fresh"), 1)
                self.assertNotEqual(
                    first["status"]["check"]["run"], second["status"]["check"]["run"]
                )
                self.assertEqual(len(http.seen), 4)
                self.assertFalse(descendants(chat.proc.pid))
                self.assertEqual(
                    [p.name for p in lab.project.iterdir()], ["test_case.py"]
                )

    def test_no_permission_no_start_and_no_unrequested_dispatch(self):
        for opt_in, check_enabled in ((True, False), (False, True), (True, True)):
            with self.subTest(opt_in=opt_in, check=check_enabled), Lab() as lab:
                if opt_in:
                    lab.env["AMD_AGENT_PREPARE_PYTHON"] = "1"
                options = ["--check", "python"] if check_enabled else []
                held = Hold("No check.")
                with chat_session(lab, [held], *options) as (chat, _):
                    chat.proc.stdin.write("Explain.\n")
                    chat.proc.stdin.flush()
                    self.assertTrue(held.entered.wait(5))
                    time.sleep(0.15)
                    self.assertEqual(
                        bool(descendants(chat.proc.pid)), opt_in and check_enabled
                    )
                    held.release.set()
                    data = json.loads(chat.proc.stdout.readline())["data"]
                    self.assertIsNone(data["status"]["check"])
                    self.assertFalse(list(lab.sessions.rglob("check-*")))
                    with closing(
                        sqlite3.connect(next(lab.sessions.rglob("history.sqlite")))
                    ) as db:
                        self.assertEqual(
                            db.execute(
                                "select count(*) from events where kind='tool_start'"
                            ).fetchone()[0],
                            0,
                        )
                self.assertFalse(descendants())

    def test_damaged_copy_bound_before_dispatch_is_discarded(self):
        with Lab() as lab:
            lab.env["AMD_AGENT_PREPARE_PYTHON"] = "1"
            (lab.project / "test_case.py").write_text(PROBE)
            held = Hold([call("run_check")])
            replies = [[call("run_check")], "OK.", held, "OK."]
            with chat_session(lab, replies, "--check", "python") as (chat, _):
                self.assertTrue(chat("Check.")["status"]["current"])
                (directory,) = lab.sessions.rglob("check-*")
                chat.proc.stdin.write("Check again.\n")
                chat.proc.stdin.flush()
                self.assertTrue(held.entered.wait(5))
                time.sleep(0.15)
                staged = directory / "test_case.py"
                original = staged.stat()
                staged.write_text(PROBE.replace("fresh", "stale"))
                os.utime(staged, ns=(original.st_atime_ns, original.st_mtime_ns))
                held.release.set()
                status = json.loads(chat.proc.stdout.readline())["data"]["status"]
                self.assertTrue(status["current"])
                self.assertTrue(status["check"]["passed"])
                self.assertIn("fresh", status["check"]["tail"])
                self.assertNotIn("stale", status["check"]["tail"])
                self.assertFalse(directory.exists())
                self.assertEqual((lab.project / "test_case.py").read_text(), PROBE)

    def test_live_edit_during_answer_invalidates_a_passing_snapshot(self):
        with Lab() as lab:
            lab.env["AMD_AGENT_PREPARE_PYTHON"] = "1"
            (lab.project / "test_case.py").write_text(PROBE)
            for i in range(16):
                directory = lab.project / f"part{i}"
                directory.mkdir()
                for j in range(64):
                    (directory / f"file{j}.rs").write_text("ok")
            held = Hold("Done.")
            replies = [[call("run_check")], "OK.", [call("run_check")], held]
            with chat_session(lab, replies, "--check", "python") as (chat, _):
                self.assertTrue(chat("Check.")["status"]["current"])
                chat.proc.stdin.write("Check again.\n")
                chat.proc.stdin.flush()
                self.assertTrue(held.entered.wait(5))
                path = lab.project / "part10/file50.rs"
                original = path.stat()
                path.write_text("no")
                os.utime(path, ns=(original.st_atime_ns, original.st_mtime_ns))
                held.release.set()
                status = json.loads(chat.proc.stdout.readline())["data"]["status"]
                self.assertTrue(status["check"]["passed"])
                self.assertTrue(status["historical"])
                self.assertFalse(status["current"])
                self.assertEqual(status["result"], "unverified")

    def test_shadowed_modules_and_failed_tests_match_cold(self):
        for name, body in (
            (
                "test_bad.py",
                "import unittest\nclass C(unittest.TestCase):\n    def test_failure(self): self.fail('expected red')\n",
            ),
            ("unittest.py", "print('project module selected')\n"),
        ):
            results = []
            for enabled in ("0", "1"):
                with self.subTest(name=name, enabled=enabled), Lab() as lab:
                    lab.env["AMD_AGENT_PREPARE_PYTHON"] = enabled
                    (lab.project / name).write_text(body)
                    with chat_session(
                        lab, [[call("run_check")], "Result."], "--check", "python"
                    ) as (chat, _):
                        actual = chat("Run tests.")["status"]["check"]
                        self.assertFalse(actual["passed"])
                        marker = (
                            "expected red"
                            if name == "test_bad.py"
                            else "project module selected"
                        )
                        self.assertIn(marker, actual["tail"])
                        results.append(
                            [
                                actual[k]
                                for k in (
                                    "valid",
                                    "passed",
                                    "exit",
                                    "command",
                                    "environment",
                                )
                            ]
                        )
            self.assertEqual(results[0], results[1])


if __name__ == "__main__":
    unittest.main()
