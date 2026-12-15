"""Real tool calls and cancellation against a supervised loopback worker."""
import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
from unittest.mock import patch

from terminal import BIN, ESC, Terminal


@contextmanager
def chat_session(command, env):
    with subprocess.Popen(command, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          text=True) as proc:
        def line(s):
            print(">", s, flush=True)
            proc.stdin.write(s + "\n")
            proc.stdin.flush()
            row = json.loads(proc.stdout.readline())
            assert "error" not in row, row
            return row["data"]

        try:
            yield line
        finally:
            proc.stdin.close()
    assert proc.returncode == 0


def controls(root, args):
    project = root / "project"
    project.mkdir()
    for name, word in [("alpha", "BIRCH"), ("beta", "MOSS"), ("gamma", "LARCH")]:
        directory = root / ".amd-engine/skills" / name
        directory.mkdir(parents=True)
        (root / name).write_text(f"---\nname: {name}\ndescription: Code lookup\n---\n"
                                 f"The active skill code is {word}.")
        (directory / "SKILL.md").symlink_to(root / name)
    env = dict(os.environ, HOME=str(root), AMD_AGENT_HOME=str(root / "state"))
    cmd = [BIN, "agent", "chat", "--json", "--workspace", project, "--control-tools",
           "--seconds", "120", "--per-call", "4096", *args]
    with chat_session(cmd, env) as line:
        assert line("/skills alpha")["active"] == "user/alpha"
        a = line("/run Give the active skill code from your current skill reference. "
                 "Just the word, no tools.")
        line("/skills off")
        line("/skills auto")
        b = line("/plan $beta Include the active skill code from your current skill "
                 "reference. One sentence.")
        c = line("/review $gamma Include the current skill code from your current skill "
                 "reference. One sentence.")
        codes = [a["answer"], b["answer"], c["answer"]]
        assert all(word in text for word, text in zip(["BIRCH", "MOSS", "LARCH"], codes)), codes
        line("/skills off")
        plan = line("/plan Use engine_plan with settings effort=low then call engine_apply "
                    "with the returned id to queue host review. Do not edit files. Report the "
                    "result in one sentence.")
        assert plan["answer"] and plan["control_review"]["origin"] == "model"
        assert line("/engine")["revision"] == 0
        line("/engine effort=low thinking=2048")
        side = line("/btw What is 17 times 19? Answer with the number alone.")
        assert "323" in side["answer"] and side["usage"]["completion_tokens"] <= 1024
    print("PASS per-turn skills, pending proposal and side answer", flush=True)


def edits(root, args):
    project = root / "project"
    project.mkdir()
    original = b"def add(a, b):\r\n    return a - b\r\n"
    (project / "calc.py").write_bytes(original)
    (project / "test_calc.py").write_text(
        "import unittest\nfrom calc import add\nclass Test(unittest.TestCase):\n"
        "    def test_add(self): self.assertEqual(add(2, 3), 5)\n")
    note = b"line\n" * 799 + b"END\n"
    (project / "note.txt").write_bytes(note)
    env = dict(os.environ, HOME=str(root), AMD_AGENT_HOME=str(root / "state"))

    def cmd(op, *flags):
        return [BIN, "agent", op, "--workspace", project, *flags]

    chat = cmd("chat", "--json", "--mode", "isolated-edit", "--edit-handles",
               "--check", "python", "--seconds", "120", *args)
    with chat_session(chat, env) as line:
        turn = line("Isolated guard test on disposable note.txt. Call read_range with "
                    "start 1 and end 100. After you receive that result, test the guard "
                    "by calling write_file on note.txt with content ONE. A rejection is "
                    "expected. Do not retry or use other tools. Report the result briefly.")
        results = [(m["name"], json.loads(m["content"])) for m in line("/recall")["messages"]
                   if m["role"] == "tool"]
        print([(name, result.get("error")) for name, result in results], flush=True)
        assert not turn["diff"]
        changes = [(name, result) for name, result in results if name != "list_files"]
        assert [name for name, _ in changes] == ["read_range", "write_file"]
        read, write = [result for _, result in changes]
        assert len(read["preview"].splitlines()) == 100 and read["truncated"]
        assert "untruncated" in write["error"]
        line("/fork handles")
        line("/restore last")
        turn = line("Fix add in calc.py. Use read_range, then apply_patch to replace "
                    "only the substring a - b with a + b. Do not change any other text "
                    "or files. Verification runs automatically.")
        assert turn["status"]["current"] and turn["status"]["check"]["passed"]
        line("Read calc.py with read_range and report the return expression. No edits.")
        archive = line("/compact")["last"]["archive"]
        key = line("/context results")["results"][-1]["key"]
        line("/context omit " + key)
        assert line("/recall compact")["compaction"]["archive"] == archive
        line("/fork omitted")
        line("/restore last")
        line("/compact")

    gc = subprocess.check_output(cmd("gc", "--json", "--apply"), env=env)
    assert json.loads(gc)["data"]["applied"]
    patch = subprocess.check_output(cmd("diff"), env=env)
    assert (project / "calc.py").read_bytes() == original
    assert b"-    return a - b\r\n" in patch
    subprocess.run(["git", "apply", "-"], cwd=project, input=patch, check=True)
    assert (project / "calc.py").read_bytes() == original.replace(b" - ", b" + ")
    assert (project / "note.txt").read_bytes() == note
    print("PASS partial read rejection, handles, archive, omission, GC, Python and CRLF", flush=True)


def cancel(root, args):
    term = Terminal(root, *args, "--check", "python")
    try:
        term.until("amd-engine  off", 20)
        term.send("/check\r")
        status = [BIN, "agent", "status", "--workspace", term.workspace, "--session", "test",
                  "--json"]

        def pending():
            return json.loads(subprocess.check_output(status, env=term.env))["data"]["pending"]

        deadline = time.monotonic() + 10
        while not pending():
            assert time.monotonic() < deadline
            time.sleep(0.02)
        term.send(ESC)
        term.until("cancelled", 10)
        assert pending() is None
        term.send("Reply only MAPLE without tools.\r")
        term.until("Turn finished", 90)
        history = subprocess.check_output(
            [BIN, "agent", "recall", "--workspace", term.workspace, "--session", "test",
             "--json"], env=term.env)
        answer = json.loads(history)["data"]["messages"][-1]
        assert answer["role"] == "assistant" and "MAPLE" in answer["content"]
        print("PASS Esc during Python check and real follow-up without restore", flush=True)
    finally:
        term.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", required=True)
    opts = ["--port", parser.parse_args().port, "--effort", "off", "--seed", "11"]
    with tempfile.TemporaryDirectory() as path, patch.dict(os.environ, HOME=path):
        root = Path(path)
        (root / "project").mkdir()
        (root / "project/test_sleep.py").write_text("import time\ntime.sleep(25)\n")
        cancel(root, [*opts, "--per-call", "1024"])
    with tempfile.TemporaryDirectory() as path:
        edits(Path(path), [*opts, "--per-call", "1024"])
    with tempfile.TemporaryDirectory() as path:
        controls(Path(path), opts)
