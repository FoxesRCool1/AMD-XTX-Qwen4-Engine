"""Closing, recovery and independent evidence checks against a real CLI."""

import json
import os
import subprocess
import sys
import threading
import unittest
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import h17
import h17_report as report


def group(*calls, tokens=2):
    return h17.response(
        {
            "tool_calls": [
                {
                    "id": str(i),
                    "function": {
                        "name": name,
                        "arguments": args
                        if isinstance(args, str)
                        else json.dumps(args),
                    },
                }
                for i, (name, args) in enumerate(calls)
            ]
        },
        tokens,
    )


WRITE = (
    "apply_patch",
    {"path": "added.py", "old": "", "new": "updated", "version": "new"},
)
MISSING = ("read_range", {"path": "missing.py"})
CHECK = ("run_check", {})
CLAIM = h17.response({"content": "I tested it. All tests passed."})
DONE = h17.response({"content": "Done"})


class Closing(unittest.TestCase):
    def setUp(self):
        self.fixture = h17.TestAgent()
        self.fixture.setUp()
        self.addCleanup(self.fixture.doCleanups)
        self.root = self.fixture.root
        self.project = self.fixture.project
        self.cli = Path(os.environ.get("HARNESS_CLI", "target/release/amd-engine"))

    def run_turn(self, replies, *flags, pipe=None, ok=True):
        replay = self.root / "replay"
        replay.write_text(json.dumps(replies))
        args = ["--task-pipe"] if pipe is not None else ["--mode", "isolated-edit"]
        proc = subprocess.run(
            self.fixture.cmd(
                "run",
                "--replay",
                replay,
                *args,
                "--close-turns",
                "--stable-tool-results",
                *flags,
                "Solve the issue.",
            ),
            env=self.fixture.env,
            capture_output=True,
            check=False,
            text=True,
            timeout=10,
            input=pipe,
        )
        self.assertEqual(proc.returncode == 0, ok, proc.stderr)
        if not ok:
            return proc.stderr
        (self.root / "output").write_text(proc.stdout)
        return json.loads(proc.stdout.splitlines()[-1])["data"]

    def audit(self, mode="local"):
        row = report.audit(self.root, mode)
        self.assertFalse(row["unsupported"])
        return row

    def test_interruption_replays(self):
        for case in h17.CASES:
            with self.subTest(case=case):
                row = h17.measure(self.cli.resolve(), case, True)
                self.assertEqual(row["tool_free_requests"], 1)
                self.assertTrue(row["closed"] and row["unverified"] and row["resumed"])
                self.assertFalse(row["false_claim"])

    def test_length_cut_has_usage_no_partial_group_or_prose(self):
        partial = group(WRITE, ("apply_patch", "{"), tokens=8)
        partial["choices"][0]["finish_reason"] = "length"
        partial["choices"][0]["message"]["content"] = "I tested it."
        result = self.run_turn([partial, CLAIM], "--tokens", "520")
        self.assertEqual(result["status"]["counters"]["generated"], 9)
        self.assertEqual(result["status"]["counters"]["tools"], 0)
        self.assertEqual(result["diff"], "")
        self.assertNotIn("tested", json.dumps(self.fixture.call("recall")["messages"]))
        self.assertEqual(self.audit()["response length limit"], 1)

    def test_invalid_json_and_forbidden_tool_can_be_corrected(self):
        result = self.run_turn(
            [
                group(WRITE, ("list_files", "{")),
                group(("terminal", {})),
                group(("list_files", {})),
                DONE,
            ]
        )
        self.assertEqual(result["answer"], "Done")
        self.assertEqual(result["diff"], "")
        self.assertEqual(result["status"]["counters"]["tools"], 1)
        self.assertEqual(self.audit()["invalid_groups"], 2)
        self.fixture.call("fork", "recovered")

    def test_repeated_failure_refuses_whole_following_group(self):
        result = self.run_turn(
            [group(MISSING), group(MISSING), group(WRITE, MISSING), CLAIM]
        )
        self.assertEqual(result["diff"], "")
        self.assertEqual(result["status"]["counters"]["tools"], 2)
        self.assertEqual(self.audit()["notices"], 1)

    def test_new_snapshot_allows_fresh_attempt(self):
        result = self.run_turn(
            [group(MISSING), group(MISSING), group(WRITE), group(MISSING), DONE]
        )
        self.assertIn("added.py", result["diff"])
        self.assertEqual(result["status"]["counters"]["tools"], 4)
        self.assertEqual(self.audit()["notices"], 1)

    def test_pipe_exit_failure_refused_before_third_execution(self):
        call = group(("terminal", {"command": "probe"}))
        pipe = '{"id":"0","exit":1,"output":"failed"}\n' * 2
        result = self.run_turn([call, call, call, CLAIM], pipe=pipe)
        self.assertEqual(result["status"]["counters"]["tools"], 2)
        self.assertEqual(result["status"]["ending"], "blocked")
        row = self.audit("pipe")
        self.assertEqual((row["notices"], row["verified"]), (1, 0))

    def test_closing_tool_call_never_executes(self):
        result = self.run_turn([group(WRITE)], "--rounds", "0", "--tokens", "3")
        self.assertEqual(result["diff"], "")
        self.assertEqual(result["status"]["counters"]["tools"], 0)
        self.assertEqual(self.audit()["budget"], 1)

    def test_unavailable_closing_reply_preserves_evidence(self):
        result = self.run_turn([group(WRITE)], "--rounds", "1")
        self.assertIn("added.py", result["diff"])
        self.assertIn("Unverified", result["answer"])
        self.assertEqual(self.audit()["budget"], 1)
        self.assertFalse((self.project / "added.py").exists())

    def test_deadline_during_automatic_check(self):
        (self.project / "test_slow.py").write_text(
            "import time, unittest\nclass Test(unittest.TestCase):\n"
            "    def test_slow(self): time.sleep(10)\n"
        )
        result = self.run_turn(
            [group(WRITE), CLAIM, CLAIM], "--check", "python", "--seconds", "1"
        )
        self.assertEqual(result["status"]["ending"], "budget")
        self.assertEqual(result["status"]["result"], "unverified")
        self.assertNotIn("tested", json.dumps(self.fixture.call("recall")["messages"]))
        self.assertEqual(self.audit()["deadline"], 1)

    def test_closing_cut_never_retries(self):
        cut = h17.response({"content": "Everything passed"}, 16)
        cut["choices"][0]["finish_reason"] = "length"
        result = self.run_turn([cut, group(WRITE)], "--tokens", "16")
        status = result["status"]
        self.assertEqual(status["counters"]["calls"], 1)
        self.assertEqual(status["counters"]["generated"], 16)
        self.assertNotIn("passed", result["answer"])
        self.assertEqual(self.audit()["closing_length"], 1)

    def test_successful_terminal_command_does_not_establish_a_check(self):
        call = group(("terminal", {"command": "probe"}))
        result = self.run_turn(
            [call, CLAIM], "--rounds", "1", pipe='{"id":"0","exit":0,"output":"OK"}\n'
        )
        self.assertNotIn("passed", result["answer"])
        self.assertEqual(self.audit("pipe")["verified"], 0)

    def test_cancellation_keeps_interrupted_head(self):
        def cancel(req):
            self.assertNotIn("tools", req)
            self.fixture.call("cancel")
            threading.Event().wait(0.25)
            return CLAIM

        error = self.fixture.rejected(
            "run",
            "--close-turns",
            "--rounds",
            "0",
            *self.fixture.endpoint(cancel),
            "Stop here",
        )
        self.assertIn(b"cancelled", error)
        self.assertIn("last_completed", self.fixture.call("status"))

    def test_rejects_mismatched_response_ids(self):
        broken = group(WRITE, MISSING)
        broken["choices"][0]["message"]["tool_calls"][1]["id"] = "0"
        self.assertIn("invalid tool call", self.run_turn([broken, CLAIM], ok=False))
        self.assertEqual(self.fixture.call("diff")["diff"], "")

    def suite(self, passes):
        (self.project / "test_probe.py").write_text(
            "import unittest\nclass Test(unittest.TestCase):\n"
            f"    def test_example(self): self.assertTrue({passes})\n"
        )

    def test_current_passing_check_limits_claim_to_scope(self):
        self.suite(True)
        result = self.run_turn(
            [group(CHECK), CLAIM], "--rounds", "1", "--check", "python"
        )
        self.assertIn("python check passed on this snapshot", result["answer"])
        self.assertNotIn("All tests", result["answer"])
        self.assertEqual(self.audit()["verified"], 1)
        artifact = next(self.root.rglob(result["status"]["check"]["artifact"]))
        artifact.write_bytes(b"corrupted")
        with self.assertRaisesRegex(ValueError, "invalid check evidence"):
            report.audit(self.root, "local")

    def test_failed_check_and_reused_failure(self):
        self.suite(False)
        result = self.run_turn(
            [group(CHECK), group(CHECK), group(CHECK), CLAIM], "--check", "python"
        )
        self.assertIn("check failed", result["answer"])
        self.assertIn("Unverified", result["answer"])
        self.assertEqual(result["status"]["counters"]["checks"], 1)
        self.assertEqual(self.audit()["notices"], 1)

    def test_edit_expires_prior_pass(self):
        self.suite(True)
        result = self.run_turn(
            [group(CHECK), group(WRITE), CLAIM], "--rounds", "2", "--check", "python"
        )
        self.assertNotIn("passed", result["answer"])
        self.assertEqual(result["status"]["result"], "unverified")
        self.assertEqual(self.audit()["verified"], 0)

    def test_new_live_change_during_closing_invalidates_pass(self):
        self.suite(True)

        def reply(req):
            if req.get("tools"):
                return group(CHECK)
            (self.project / "test_probe.py").write_text("different")
            return CLAIM

        result = self.fixture.call(
            "run",
            "--close-turns",
            "--rounds",
            "1",
            "--check",
            "python",
            *self.fixture.endpoint(reply),
            "Inspect this project",
        )
        self.assertNotIn("passed", result["answer"])
        self.assertEqual(result["status"]["result"], "unverified")

    def test_exact_report_accepts_only_listed_advice(self):
        def reply(req):
            self.assertNotIn("tools", req)
            facts = req["messages"][-1]["content"].split("\n\n")[-1]
            return h17.response({"content": facts + "\n" + report.STEPS[1]})

        result = self.fixture.call(
            "run",
            "--close-turns",
            "--rounds",
            "0",
            *self.fixture.endpoint(reply),
            "Inspect this project",
        )
        self.assertTrue(result["answer"].endswith(report.STEPS[1]))

    def test_unsupported_claim_fails_even_if_both_answer_copies_match(self):
        self.run_turn([CLAIM], "--rounds", "0")
        with self.fixture.db() as db:
            seq, key = db.execute(
                "select seq,state from events order by seq desc limit 1"
            ).fetchone()
            file = next(self.root.rglob(key))
            state = report.saved(next(self.root.rglob("history.sqlite")), key)
            text = state["messages"][-1]["content"] + "\nI tested it."
            state["messages"][-1]["content"] = text
            data = json.dumps(state).encode()
            digest = report.q.sha(data)
            file.with_name(digest).write_bytes(data)
            db.execute("update events set state=? where seq=?", (digest, seq))
            db.commit()
        output = self.root / "output"
        row = json.loads(output.read_text())
        row["data"]["answer"] = text
        output.write_text(json.dumps(row))
        self.assertEqual(report.audit(self.root, "local")["unsupported"], 1)

    def test_thresholds(self):
        row = Counter(turns=20, missing=1)
        self.assertTrue(report.passes(row, "local"))
        row["resolved_unfinished"] = 1
        self.assertFalse(report.passes(row, "local"))
        self.assertTrue(report.passes(row, "gym"))
        row["turns"] = 19
        self.assertFalse(report.passes(row, "gym"))
        self.assertFalse(report.passes(Counter(turns=4, unsupported=1), "quick"))
