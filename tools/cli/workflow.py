"""One-shot reviewed fix, five ordinary follow-ups and evidence on a supervised endpoint."""
from pathlib import Path
import argparse
import os
import subprocess
import json
import tempfile
import sqlite3

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--port", required=True)
parser.add_argument("--seed", default="11")
args = parser.parse_args()
with tempfile.TemporaryDirectory() as path:
    root = Path(path)
    project = root / "project"
    project.mkdir()
    original = "def add(a, b):\n    return a - b\n"
    (project / "calc.py").write_text(original)
    env = dict(os.environ, AMD_AGENT_HOME=str(root / "state"))
    cli = os.getenv("HARNESS_CLI", "target/release/amd-engine")
    cmd = [cli, "agent", "chat", "--json", "--workspace", project, "--port", args.port,
           "--mode", "isolated-edit", "--check", "python", "--tokens", "8192",
           "--rounds", "32", "--seconds", "180", "--effort", "off", "--seed", args.seed]
    task = ("Fix add in calc.py to add integers. Add a unittest regression in a new test_calc.py. "
            "Only use these two paths. Verify with unittest discovery.")
    with subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          text=True, env=env) as p:
        def line(s):
            p.stdin.write(s + "\n")
            p.stdin.flush()
            v = json.loads(p.stdout.readline())
            print(json.dumps(v), flush=True)
            if "error" in v:
                raise RuntimeError(v["error"])
            return v["data"]

        try:
            reviewed = False
            try:
                row = line("/swarm " + task)
                assert row["report"]["width"] == 1
                reviewed = True
            except RuntimeError as err:
                print(f"REJECTED {err}", flush=True)
                assert not line("/status")["changed"]
                row = line(task)
            assert row["status"]["current"] and row["status"]["check"]["passed"]
            assert (project / "calc.py").read_text() == original
            assert line("/engine")["settings"]["swarm"] is False
            for _ in range(5):
                row = line("Reply only OK without tools.")
                assert "report" not in row
            status = line("Hast du das getestet?")
            assert status["current"] and status["counters"] == row["status"]["counters"]
            snap = line("/snapshot")["saved"]
            assert line("Mach 64k und Effort low.")["next_request"]["window"] == 65536
            line("/compact")
            line(f"/restore {snap}")
            assert line("/engine undo")["next_request"]["effort"] == "off"
            # Check progress in another process while this worker owns the slot.
            p.stdin.write("Write 500 numbered facts about geometry.\n")
            p.stdin.flush()
            import time
            db = sqlite3.connect(next(root.rglob("history.sqlite")))
            deadline = time.monotonic() + 15
            while db.execute("select kind from events order by seq desc limit 1").fetchone()[0] != "request":
                assert time.monotonic() < deadline
                time.sleep(0.01)
            time.sleep(0.4)
            direct = [cli, "agent", "run", "--workspace", project, "--json", "Hast du das getestet?"]
            status = json.loads(subprocess.check_output(direct, env=env))["data"]
            assert status["current"] and status["check"]["passed"]
            assert db.execute("select kind from events order by seq desc limit 1").fetchone()[0] == "request"
            subprocess.check_call([cli, "agent", "cancel", "--workspace", project], env=env)
            assert "cancelled" in json.loads(p.stdout.readline())["error"]
            print("PASS workflow" if reviewed else "PASS follow-ups after rejection and single-agent fix")
        finally:
            p.stdin.close()
