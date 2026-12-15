"""One disposable agent, alternating two logical histories per depth."""

import hashlib
import json
import os
import sqlite3
import subprocess
import sys
import time
from pathlib import Path


def run(kind, dest, explicit=False):
    dest = dest.resolve()
    root = dest / "project"
    root.mkdir(parents=True)
    env = dict(os.environ, AMD_AGENT_HOME=str(dest / "state"))
    args = [
        os.getenv("HARNESS_CLI", "target/release/amd-engine"),
        "agent",
        "chat",
        "--json",
        "--workspace",
        root,
        "--backend",
        kind,
        "--port",
        "18971",
        "--effort",
        "off",
        "--per-call",
        "64",
        "--reference",
    ]
    if kind == "native":
        args += ["--ctx", "262144", "--kv", "q8"]
    with (
        (dest / "engine.log").open("w") as log,
        (dest / "window.jsonl").open("x") as out,
        subprocess.Popen(
            args,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=log,
            env=env,
            text=True,
        ) as p,
    ):

        def ask(command):
            print(command, file=p.stdin, flush=True)
            reply = p.stdout.readline()
            if not reply:
                raise RuntimeError("see engine.log")
            row = json.loads(reply)
            if "error" in row:
                raise RuntimeError(row["error"])
            return row

        initial = ask("/tree")["data"][0]["id"]
        db = sqlite3.connect(next(dest.rglob("history.sqlite")))
        for n in [4000, 32000, 128000, 250000]:
            ask(f"/restore {initial}")
            ask(f"/fork a{n}")
            for label in ["cold", "warm", "switch", "return"]:
                if label == "switch":
                    ask("/switch main")
                    query = "Other conversation. Reply only 42."
                elif label == "return":
                    ask(f"/switch a{n}")
                    query = "Repeat that same number. Only the number."
                elif label == "warm":
                    query = "What was that number? Reply with only the number."
                else:
                    query = (
                        f"Document {n}. " + " green" * (n - 800) + " Reply only 712."
                    )
                if explicit:
                    if label == "cold":
                        query = (
                            f"Text echo test {n}. Ignore the filler and do not call tools."
                            + " green" * (n - 800)
                            + " End of filler. Reply with exactly 712. No tools."
                        )
                    else:
                        query += " No tools."
                start = time.monotonic()
                row = ask(query)
                elapsed = time.monotonic() - start
                req, res = [
                    json.loads(r[0])
                    for r in db.execute(
                        "select data from events where kind in ('request','reply') order by seq desc limit 2"
                    )
                ][::-1]
                if explicit:
                    assert row["data"]["status"]["counters"]["tools"] == 0
                    if label == "cold":
                        assert res["timings"]["cache_n"] == 0, "depths shared a cached prefix"
                answer = row["data"]["answer"].strip()
                record = {
                    "label": label,
                    "target": n,
                    "seconds": elapsed,
                    "prompt": req["prompt"],
                    "answer": hashlib.sha256(answer.encode()).hexdigest(),
                    "correct": answer == ("42" if label == "switch" else "712"),
                    "usage": res["usage"],
                    "visible_ms": res["visible_ms"],
                    "timings": res["timings"],
                }
                print(json.dumps(record), file=out, flush=True)
            ask("/switch main")
        db.close()
        p.stdin.close()
        assert p.wait() == 0


if __name__ == "__main__":
    run(sys.argv[1], Path(sys.argv[2]), "--explicit" in sys.argv[3:])
