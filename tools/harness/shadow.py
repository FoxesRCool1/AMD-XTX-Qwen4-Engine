"""One isolated native draft and one real turn, no unsent draft in history."""

import json
import os
import sqlite3
import subprocess
import sys
from pathlib import Path

dest = Path(sys.argv[1]).resolve()
project = dest / "project"
project.mkdir()
(project / "a.py").write_text("a = 3")
(project / "b.py").write_text("b = 4")
env = dict(
    os.environ,
    AMD_AGENT_HOME=str(dest / "state"),
    AMD_DECISION_ASSETS="runs/decision/assets",
)
args = [
    os.getenv("HARNESS_CLI", "target/release/amd-engine"),
    "agent",
    "chat",
    "--json",
    "--workspace",
    project,
    "--backend",
    "native",
    "--hash-weights",
    "--shadow",
    os.getenv("HARNESS_DIAGNOSTIC", "runs/decision/harness/diagnostic"),
    "--draft-context",
    "--draft-prefill",
    "--tool-overlap",
]
text = (
    "/draft never-send-this-text\n/draft Read a.py and b.py using two read_range calls together. "
    "What is their sum? Reply only with the number.\n/submit\n/status\n"
)
with (dest / "engine.log").open("w") as log:
    p = subprocess.run(
        args,
        check=False,
        input=text,
        capture_output=False,
        stdout=subprocess.PIPE,
        stderr=log,
        env=env,
        text=True,
        timeout=180,
    )
    p.check_returncode()
rows = [json.loads(line)["data"] for line in p.stdout.splitlines()]
assert rows[0].get("cancelled") and rows[1]["prefill_tokens"]
db = sqlite3.connect(next(dest.rglob("history.sqlite")))
events = [
    (k, json.loads(d))
    for k, d in db.execute("select kind,data from events order by seq")
]
db.close()
decisions = [d for k, d in events if k == "decision"]
assert len(decisions) == 1 and not decisions[0]["applied"]
assert not decisions[0].get("fallback")
for path in (dest / "state").rglob("*"):
    if path.is_file():
        assert b"never-send-this-text" not in path.read_bytes()
result = {
    "answer": rows[2]["answer"],
    "counters": rows[-1]["counters"],
    "proposal": decisions[0]["proposal"],
    "draft_tokens": rows[1]["prefill_tokens"],
    "first_cache": next(d["timings"]["cache_n"] for k, d in events if k == "reply"),
}
assert result["answer"].strip() == "7"
assert result["first_cache"] == result["draft_tokens"] - 1
(dest / "result.json").write_text(json.dumps(result))
print(result)
