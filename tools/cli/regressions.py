"""Regression cases for the public CLI with disposable sessions and no model."""
import json
import os
import subprocess
import tempfile
import time
import unittest
from pathlib import Path
from unittest.mock import patch

from terminal import BIN, ESC, Terminal


def response(name=None, **args):
    message = {"content": "finished"}
    if name:
        arguments = {} if name == "run_check" else {"path": "app.py", **args}
        call = {"name": name, "arguments": json.dumps(arguments)}
        message = {"tool_calls": [{"id": name, "function": call}]}
    return {"choices": [{"message": message, "finish_reason": "tool_calls" if name else "stop"}],
            "usage": {"completion_tokens": 1}}


class Regressions(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.project = self.root / "project"
        self.project.mkdir()
        self.file = self.project / "app.py"
        self.script = self.root / "script"
        self.env = dict(os.environ, HOME=str(self.root), AMD_AGENT_HOME=str(self.root / "state"))

    def cmd(self, op, *args):
        return [BIN, "agent", op, "--workspace", self.project, *args]

    def call(self, *args):
        data = subprocess.check_output(self.cmd(*args, "--json"), env=self.env, timeout=5)
        return json.loads(data)["data"]

    def chat(self, *messages):
        cmd = self.cmd("chat", "--json", "--mode", "isolated-edit", "--edit-handles",
                       "--replay", self.script)
        rows = subprocess.check_output(cmd, env=self.env, timeout=5,
                                       input=("\n".join(messages) + "\n").encode())
        results = [json.loads(row) for row in rows.splitlines()]
        self.assertEqual(len(results), len(messages))
        for row in results:
            self.assertNotIn("error", row)
        return [row["data"] for row in results]

    def edit(self, *calls):
        self.script.write_text(json.dumps([*calls, response()]))
        turn, history = self.chat("edit", "/recall")
        return turn, [json.loads(row["content"]) for row in history["messages"]
                      if row["role"] == "tool"][-len(calls):]

    def test_partial_read(self):
        self.file.write_text("first\n" + "line\n" * 799)
        turn, (read, write, patch) = self.edit(
            response("read_range"), response("write_file", content="one\n"),
            response("apply_patch", old="first", new="safe"))
        self.assertTrue(read["truncated"])
        self.assertIn("error", write)
        self.assertIn("version", patch)
        self.assertIn("+safe", turn["diff"])
        self.assertNotIn("-line", turn["diff"])

    def test_byte_and_start_limits(self):
        self.file.write_text("x" * 4096 + "\nlast")
        turn, results = self.edit(
            response("read_range"), response("write_file", content="one"),
            response("read_range", start=2), response("write_file", content="two"))
        for read, write in zip(results[::2], results[1::2]):
            self.assertTrue(read["truncated"])
            self.assertIn("error", write)
        self.assertFalse(turn["diff"])

    def test_handles_and_omissions_round_trip(self):
        self.file.write_text("first\n")
        turn, (read, write) = self.edit(response("read_range"), response("write_file", content="ok\n"))
        self.assertFalse(read["truncated"])
        self.assertIn("version", write)
        self.assertIn("+ok", turn["diff"])
        self.chat("/fork changes", "/restore last")
        # A newer read-only group can be archived while an edit result stays active.
        self.script.write_text(json.dumps([response("read_range"), response()]))
        _, compact, results = self.chat("inspect", "/compact", "/context results")
        row = results["results"][-1]
        self.assertEqual(row["later_text_bytes"], len("finished") + len("inspect") + len("finished"))
        key = row["key"]
        _, recall, *_ = self.chat("/context omit " + key, "/recall compact", "/fork omitted",
                                  "/restore last", "/compact")
        self.assertEqual(recall["compaction"]["archive"], compact["last"]["archive"])
        self.assertTrue(self.call("gc", "--apply")["applied"])
        self.chat("/restore last")

    def test_crlf_diff(self):
        self.file.write_bytes(b"old\r\nunchanged\r\n")
        self.edit(response("read_range"), response("apply_patch", old="old", new="new"))
        diff = subprocess.check_output(self.cmd("diff"), env=self.env)
        self.assertIn(b"-old\r\n", diff)
        subprocess.run(["git", "apply", "-"], cwd=self.project, input=diff, check=True)
        self.assertEqual(self.file.read_bytes(), b"new\r\nunchanged\r\n")

    def test_cached_reads_and_new_files(self):
        self.file.write_text("unchanged\n" * 800)
        for _ in range(2):
            turn, (read, write) = self.edit(
                response("read_range"), response("write_file", content="bad\n"))
            self.assertTrue(read["truncated"])
            self.assertIn("error", write)
            self.assertFalse(turn["diff"])
        self.assertTrue(read["reused"])
        turn, _ = self.edit(response("write_file", path="new.py", content="first\n"))
        self.assertIn("+first", turn["diff"])

    @unittest.skipIf(os.getenv("CLI_HTTP_ONLY") == "1", "requires Bubblewrap")
    def test_escape_during_checks(self):
        (self.project / "test_sleep.py").write_text("import time\ntime.sleep(25)\n")
        for session, command, replies in [
            ("direct", "/check", []),
            ("tool", "please verify", [response("run_check")]),
            ("automatic", "edit", [response("write_file", content="new"), response()]),
        ]:
            self.script.write_text(json.dumps([*replies, response()]))
            term = Terminal(self.root, "--check", "python", "--mode", "isolated-edit",
                            "--edit-handles", "--replay", self.script, session=session)
            try:
                term.until("REPLAY")
                term.send(command + "\r")
                status = self.cmd("status", "--session", session, "--json")
                for _ in range(100):
                    data = json.loads(subprocess.check_output(status, env=term.env))["data"]
                    if data["pending"]:
                        break
                    time.sleep(0.02)
                else:
                    self.fail(f"no active check in {session}")
                term.send(ESC)
                term.until("cancelled")
                data = json.loads(subprocess.check_output(status, env=term.env))["data"]
                self.assertIsNone(data["pending"])
                self.assertFalse(data["current"])
                term.send("continue\r")
                term.until("Turn finished")
            finally:
                term.close()

    def test_symlink_preferences_path_editor_and_termination(self):
        self.script.write_text("[]")
        home = self.root / "link"
        home.symlink_to(self.root)
        config = self.root / ".amd-engine"
        config.mkdir()
        (config / "tui.json").symlink_to(self.root / "prefs")
        (self.root / "prefs").write_text('{"ascii":true}')
        editor = self.root / "draft-editor"
        editor.write_text('#!/bin/sh\nprintf edited >> "$1"\n')
        editor.chmod(0o700)
        with patch.dict(os.environ, HOME=str(home), EDITOR=editor.name,
                        PATH=str(self.root) + os.pathsep + os.environ["PATH"]):
            os.environ.pop("VISUAL", None)
            term = Terminal(self.root, "--replay", self.script)
        try:
            term.until("REPLAY")
            term.send(b"draft-\x05")
            term.until("draft-edited|")
            term.proc.terminate()
            term.proc.wait(timeout=3)
        finally:
            term.close()

    def test_bad_config_and_absolute_path(self):
        config = self.root / ".amd-engine/mcp.json"
        config.parent.mkdir()
        config.write_text("[]")
        self.script.write_text(json.dumps([response()]))
        cmd = self.cmd("chat", "--json", "--replay", self.script)
        rows = subprocess.check_output(cmd, env=self.env, input=b"/mcp\n/efort\n/home/me/app.py crashes\n")
        bad, typo, path = map(json.loads, rows.splitlines())
        self.assertIn("mcp.json", bad["error"])
        self.assertIn("/help", typo["error"])
        self.assertLess(len(typo["error"]), 160)
        self.assertEqual(path["data"]["answer"], "finished")


if __name__ == "__main__":
    unittest.main()
