"""Small mechanical control. One invocation per fresh worker."""

import argparse
import hashlib
import json
import os
import sqlite3
import subprocess
import time
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("mode", choices=["run", "swarm", "swarm2"])
parser.add_argument("path")
parser.add_argument("--park", type=int)
parser.add_argument("--feature", action="store_true")
options = parser.parse_args()
mode, path = options.mode, options.path
dest = Path(path).resolve()
root = dest / "project"
root.mkdir(parents=True)
env = dict(os.environ, AMD_AGENT_HOME=str(dest / "state"))
source = "def add(a, b):\n    return a - b\n"
if options.feature:
    source = source.replace("a - b", "a + b")
(root / "calc.py").write_text(source)
args = [
    os.getenv("HARNESS_CLI", "target/release/amd-engine"),
    "agent",
    mode,
    "--workspace",
    root,
    "--json",
    "--backend",
    "native",
    "--seqs",
    "2" if mode == "swarm2" else "1",
    "--mode",
    "isolated-edit",
    "--check",
    "python",
    "--effort",
    "off",
    "--tokens",
    "8192",
    "--rounds",
    "32",
    "--seconds",
    "180",
    (
        "Fix add in calc.py to add integers. Add a unittest regression in a new test_calc.py. "
        "Only use these two paths. Verify with unittest discovery."
    ),
]
if options.feature:
    args[-1] = (
        "Add abs_diff(a, b) in calc.py returning the absolute difference of two integers. "
        "Keep add unchanged. Add unittest coverage for both orders and equality in a new "
        "test_calc.py. Only use these two paths. Verify with unittest discovery."
    )
    if mode != "run":
        args.insert(-1, "--feature")
if options.park is not None:
    args[-1:-1] = ["--park", str(options.park)]
start = time.monotonic()
p = subprocess.run(
    args, check=False, text=True, env=env, capture_output=True, timeout=220
)
elapsed = time.monotonic() - start
(dest / "engine.log").write_text(p.stderr)
(dest / "answer.json").write_text(p.stdout)
assert (root / "calc.py").read_text() == source
db = sqlite3.connect(next(dest.rglob("history.sqlite")))
events = [
    (k, dict(json.loads(d), branch_id=branch))
    for k, d, branch in db.execute("select kind,data,branch from events order by seq")
]
db.close()
replies = [d for k, d in events if k == "reply"]
# Per-request pair_rounds charges a shared GPU window to both clients.
# Count the matching A/B windows once, and keep the raw counts for audit.
siblings = {
    role: sum(
        d["timings"].get("sibling_rounds", 0)
        for d in replies
        if d["branch_id"].endswith("_" + role)
    )
    for role in ("A", "B")
}
summary = {
    "mode": mode,
    "feature": options.feature,
    "park": options.park,
    "evictions": sum(r["timings"]["evicted_n"] for r in replies),
    "budget": {"seconds": 180, "tokens": 8192, "rounds": 32},
    "seconds": elapsed,
    "exit": p.returncode,
    "calls": len(replies),
    "pair_rounds": sum(r["timings"]["pair_rounds"] for r in replies),
    "generated": sum(r["usage"]["completion_tokens"] for r in replies),
    "fresh": sum(r["timings"]["prompt_n"] for r in replies),
    "sibling_rounds": siblings,
    "shared_windows": siblings["A"] if siblings["A"] == siblings["B"] else None,
    "checks": [
        (d if k == "check_end" else d["output"])["passed"]
        for k, d in events
        if k == "check_end" or (k == "tool_end" and "passed" in d["output"])
    ],
    "stop": events[-1][0],
}
if p.returncode == 0:
    data = json.loads(p.stdout)["data"]
    status = data["status"]
    report = data.get("report", {})
    summary.update(
        snapshot=status["snapshot"],
        answer_sha256=hashlib.sha256(data["answer"].encode()).hexdigest(),
        diff_sha256=hashlib.sha256(data["diff"].encode()).hexdigest(),
        width=report.get("width", 1),
        parent_return=report.get("parent_return"),
        current=status["current"],
    )
    assert summary["generated"] <= summary["budget"]["tokens"]
    if report:
        assert report["shared_windows"] == summary["shared_windows"]
        assert (
            report["green"]["snapshot"]
            == report["final"]["snapshot"]
            == status["snapshot"]
        )
        assert report.get("feature", False) == options.feature
        if not options.feature:
            assert report["red"]["passed"] is False
(dest / "summary.json").write_text(json.dumps(summary))
print(summary)
if "GPU error" in p.stderr or "device lost" in p.stderr:
    raise SystemExit(1)
