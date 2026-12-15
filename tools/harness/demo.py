"""Mechanics demo only. Never count this fixture as an independent quality result."""

import argparse
import hashlib
import json
import os
import sqlite3
import subprocess
import time
from pathlib import Path


def run(binary, backend, dest, extra=()):
    dest = dest.resolve()
    dest.mkdir(parents=True, exist_ok=False)
    root = dest / "project"
    root.mkdir()
    original = "def add(a, b):\n    return a - b\n"
    (root / "calc.py").write_text(original)
    (root / "test_calc.py").write_text("""import unittest
from calc import add
class Tests(unittest.TestCase):
    def test_add(self):
        self.assertEqual(add(2, 3), 5)
""")
    note = dest / "contract.md"
    note.write_text("Addition must work for negative integers too.")
    state = dest / "state"
    env = dict(os.environ, AMD_AGENT_HOME=str(state))
    common = ["--workspace", root, "--json"]
    chat = [
        binary,
        "agent",
        "chat",
        *common,
        "--backend",
        backend,
        "--port",
        "18971",
        "--mode",
        "isolated-edit",
        "--check",
        "python",
        "--effort",
        "off",
        *extra,
    ]
    lines = [
        "Fix add in calc.py to add two numbers. Change only calc.py. Run the tests.",
        *["Reply only OK without tools."] * 5,
        "/status",
        "/btw Hast du das getestet?",
        "/fork alternate",
        "/pin Preserve integer support.",
        "/attach " + str(note),
        "/compact",
        "/context",
    ]
    then = time.monotonic()
    p = subprocess.run(
        chat,
        check=False,
        input="\n".join(lines) + "\n",
        env=env,
        text=True,
        capture_output=True,
        timeout=300,
    )
    elapsed = time.monotonic() - then
    (dest / "demo.jsonl").write_text(p.stdout)
    (dest / "engine.log").write_text(p.stderr)
    p.check_returncode()
    rows = [json.loads(line) for line in p.stdout.splitlines()]
    assert len(rows) == len(lines)
    data = [r["data"] for r in rows]
    assert data[6]["counters"] == data[7]["counters"]
    assert data[7]["current"] and data[7]["check"]["passed"], data[7]
    assert (root / "calc.py").read_text() == original
    assert "a + b" in data[0]["diff"]
    for cmd in [["recall"], ["switch", "main"], ["status"]]:
        row = json.loads(
            subprocess.check_output([binary, "agent", *cmd, *common], env=env)
        )
        if cmd[0] == "recall":
            assert (
                row["data"]["pins"] == ["Preserve integer support."]
                and row["data"]["attachments"]
                and row["data"]["sources"]["Preserve integer support."]
                == rows[9]["commit"]
            )
        if cmd[0] == "status":
            assert (
                row["data"]["current"]
                and row["data"]["snapshot"] == data[7]["snapshot"]
            )
    db = sqlite3.connect(next(state.rglob("history.sqlite")))
    prompts = [
        json.loads(r[0])["prompt"]
        for r in db.execute("select data from events where kind='request' order by seq")
    ]
    db.close()
    report = {
        "backend": backend,
        "seconds": elapsed,
        "original_unchanged": True,
        "counters": data[7]["counters"],
        "diff": hashlib.sha256(data[0]["diff"].encode()).hexdigest(),
        "prompts": prompts,
        "compaction": data[-1]["last"],
        "checked": True,
    }
    (dest / "result.json").write_text(json.dumps(report, indent=2))
    print(report)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("backend", choices=["native", "http"])
    parser.add_argument("dest", type=Path)
    parser.add_argument("--binary", default="target/release/amd-engine")
    a = parser.parse_args()
    run(a.binary, a.backend, a.dest)
