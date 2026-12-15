"""One native process per XTX control. Compare actual requests and tool results."""

import argparse
import hashlib
import json
import os
import sqlite3
import subprocess
import time
from contextlib import closing
from pathlib import Path

QUESTION = (
    "Read a.py and b.py using two read_range calls together. "
    "What is their sum? Reply only with the number."
)
ARMS = {
    "disabled": [],
    "shadow": [
        "--shadow",
        os.getenv("HARNESS_DIAGNOSTIC", "runs/decision/harness-h11/diagnostic"),
    ],
    "context": ["--draft-context"],
    "prefill": ["--draft-prefill"],
    "overlap": ["--tool-overlap"],
    "replace": ["--draft-context", "--draft-prefill"],
}


def run(arm, root):
    root = root.resolve()
    project = root / "project"
    project.mkdir(parents=True)
    (project / "a.py").write_text("a = 3")
    (project / "b.py").write_text("b = 4")
    state = root / "state"
    cli = Path(os.getenv("HARNESS_CLI", "target/release/amd-engine"))
    with cli.open("rb") as file:
        binary = hashlib.file_digest(file, "sha256").hexdigest()
    cmd = [
        cli,
        "agent",
        "chat",
        "--json",
        "--workspace",
        project,
        "--backend",
        "native",
        "--hash-weights",
        "--seed",
        "11",
        *ARMS[arm],
    ]
    env = dict(
        os.environ,
        AMD_AGENT_HOME=str(state),
        AMD_DECISION_ASSETS="runs/decision/assets",
    )
    start = time.monotonic()
    with (
        (root / "engine.log").open("x") as log,
        subprocess.Popen(
            cmd,
            text=True,
            env=env,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=log,
        ) as proc,
    ):

        def send(s):
            print(s, file=proc.stdin, flush=True)

        def read():
            line = proc.stdout.readline()
            if not line:
                raise RuntimeError("see engine.log")
            obj = json.loads(line)
            if "error" in obj:
                raise RuntimeError(obj["error"])
            return obj["data"]

        send("/status")
        read()
        loaded = time.monotonic()
        draft = {}
        cancelled = False
        if arm in ("context", "prefill", "replace"):
            if arm == "replace":
                send("/draft unsubmitted-canary " + " green" * 28000)
            send("/draft " + QUESTION)
            if arm == "replace":
                cancelled = read().get("cancelled", False)
            draft = read()
        ready = time.monotonic()
        send("/submit" if draft else QUESTION)
        result = read()
        finished = time.monotonic()
        send("/quit")
        proc.stdin.close()
        assert proc.wait(timeout=45) == 0
    history = next(state.rglob("history.sqlite"))
    with closing(sqlite3.connect(history)) as db:
        events = [
            (k, json.loads(v))
            for k, v in db.execute("select kind,data from events order by seq")
        ]
        head = db.execute(
            "select state from events order by seq desc limit 1"
        ).fetchone()[0]
    messages = json.loads((history.parent / "objects" / head).read_bytes())["messages"]
    for path in state.rglob("*"):
        if path.is_file():
            assert b"unsubmitted-canary" not in path.read_bytes()
    answers = [v for k, v in events if k == "reply"]
    decisions = [v for k, v in events if k == "decision"]
    tools = [
        (m["name"], json.loads(m["content"])["path"])
        for m in messages
        if m["role"] == "tool"
    ]
    summary = {
        "arm": arm,
        "binary": binary,
        "startup_s": loaded - start,
        "draft_ms": (ready - loaded) * 1000,
        "submit_ms": (finished - ready) * 1000,
        "cancelled": cancelled,
        "draft_tokens": draft.get("prefill_tokens", 0),
        "prompt_digests": [v["prompt"] for k, v in events if k == "request"],
        "finish": [v["finish"] for v in answers],
        "generated": [v["usage"]["completion_tokens"] for v in answers],
        "fresh": [v["timings"]["prompt_n"] for v in answers],
        "cached": [v["timings"]["cache_n"] for v in answers],
        "tools": tools,
        "answer": result["answer"].strip(),
        "decision": [
            {
                k: v.get(k)
                for k in ("proposal", "applied", "eligible", "reason", "truncated")
            }
            for v in decisions
        ],
        "parallel_reads": sum(k == "reads_overlap" for k, _ in events),
    }
    (root / "result.json").write_text(json.dumps(summary, indent=2) + "\n")
    print(json.dumps(summary))
    assert summary["answer"] == "7"
    assert sorted(tools) == [("read_range", "a.py"), ("read_range", "b.py")]
    assert len(decisions) == (arm == "shadow")
    assert not decisions or decisions[0]["proposal"] and not decisions[0]["applied"]
    assert summary["parallel_reads"] == (arm == "overlap")
    if arm in ("prefill", "replace"):
        assert summary["cached"][0] == summary["draft_tokens"] - 1 > 0
    else:
        assert summary["cached"][0] == 0
    if arm == "replace":
        assert cancelled


def compare(paths):
    rows = [json.loads((d / "result.json").read_text()) for d in paths]
    assert [r["arm"] for r in rows] == ["disabled", *ARMS]
    assert len({r["binary"] for r in rows[1:]}) == 1

    def inputs(row):
        return [x + y for x, y in zip(row["cached"], row["fresh"], strict=True)]

    for index, r in enumerate(rows):
        for key in ("answer", "tools", "prompt_digests", "finish", "generated"):
            assert r[key] == rows[0][key], (r["arm"], key)
        assert inputs(r) == inputs(rows[0]), r["arm"]
        print(
            r["arm"] if index else "reference",
            r["cached"],
            r["fresh"],
            round(r["draft_ms"], 1),
            round(r["submit_ms"], 1),
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arm", choices=[*ARMS, "compare"])
    parser.add_argument("paths", type=Path, nargs="+")
    opts = parser.parse_args()
    if opts.arm == "compare":
        compare(opts.paths)
    else:
        assert len(opts.paths) == 1
        run(opts.arm, opts.paths[0])
