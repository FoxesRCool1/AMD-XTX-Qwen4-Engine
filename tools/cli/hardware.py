"""One real, already supervised, loopback AMD-Engine endpoint. Never launches a worker."""
import argparse
import hashlib
import json
from pathlib import Path
import random
import sqlite3
import statistics
import subprocess
import sys
import tempfile
import time
from terminal import BIN, Terminal, F5, DOWN, ESC

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "harness"))
from session_state import saved


def events(term, session):
    path = next((term.root / "sessions").glob(f"*/{session}/history.sqlite"))
    with sqlite3.connect(f"file:{path}?mode=ro", uri=True) as db:
        return [(kind, json.loads(data)) for kind, data in
                db.execute("select kind,data from events order by seq")]


def live(path, port):
    args = ["--port", port, "--per-call", "1024", "--seed", "11"]
    project = path / "project"
    project.mkdir()
    (project / "note.txt").write_text("The test code is MAPLE.")
    term = Terminal(path, *args, w=120, h=40)
    try:
        term.until("amd-engine  auto", 15)
        term.send(F5)
        term.until("Effort low")
        term.send(DOWN + DOWN + b"\r")
        term.until("backend ", 20)
        term.until("amd-engine  low")
        term.send("/engine effort=high context=256k\r")
        term.until("backend capacity", 15)
        term.until("amd-engine  low")
        term.send("Use list_files then read_range on note.txt and report the test code.\r")
        term.until("Turn finished", 400)
        term.send(b"\x0f")
        term.until("Tool results")
        term.send(ESC)
        term.until("Turn finished")
        ev = events(term, "test")
        tools = [v["name"] for kind, v in ev if kind == "tool_start"]
        assert "read_range" in tools, tools
        print(json.dumps({"tools": tools, "calls": [
            v["usage"] for kind, v in ev if kind == "reply"]}), flush=True)
        term.send("Write a very long story about a trip to the moon.\r")
        term.until("Generating", 15)
        time.sleep(0.35)
        term.send(ESC)
        term.until("cancelled", 10)
        assert any(k == "interrupted" for k, _ in events(term, "test"))
        term.send("Hast du das getestet?\r")
        term.until("unverified", 5)
        print("PASS real tool, change, rejection, cancellation and status", flush=True)
    finally:
        term.close()


def pair(path, port, session, tui, seed):
    args = ["--port", port, "--per-call", "512", "--effort", "off", "--seed", str(seed)]
    prompt = "Write the numbers one through thirty in English, separated by spaces. No commentary."
    term = Terminal(path, *args, session=session) if tui else None
    if tui:
        try:
            term.until("amd-engine  off", 20)
            term.send(prompt + "\r")
            term.until("Turn finished", 240)
        finally:
            term.close()
    else:
        import os
        from types import SimpleNamespace
        term = SimpleNamespace(root=path)
        env = dict(os.environ, AMD_AGENT_HOME=str(path / "sessions"))
        p = subprocess.run([BIN, "agent", "chat", "--plain", "--workspace", path / "project",
                            "--session", session, *args], input=prompt + "\n/quit\n",
                           env=env, text=True, capture_output=True, check=True, timeout=260)
        if p.stderr:
            raise RuntimeError(p.stderr)
    ev = events(term, session)
    r, = [v for k, v in ev if k == "reply"]
    db = next((path / "sessions").glob(f"*/{session}/history.sqlite"))
    with sqlite3.connect(db) as con:
        key, = con.execute("select state from events where kind='turn'").fetchone()
    msg = saved(db, key)["messages"][-1]
    t = r["timings"]
    return {"seed": seed, "tui": tui, "output": hashlib.sha256(msg["content"].encode()).hexdigest(),
            "rate": t["predicted_n"] * 1000 / t["predicted_ms"],
            **{k: t[k] for k in ("predicted_n", "prompt_n", "cache_n", "draft_n",
                                 "draft_n_accepted", "predicted_ms", "prompt_ms", "total_ms")}}


def measure(path, port, count):
    (path / "project").mkdir()
    print(json.dumps({"warmup": pair(path, port, "warmup", False, 1)}), flush=True)
    losses = []
    for i in range(count):
        a, b = [pair(path, port, f"pair{i}_{int(tui)}", tui, i + 1)
                for tui in ([True, False] if i % 2 else [False, True])]
        plain, screen = (b, a) if a["tui"] else (a, b)
        loss = 100 * (1 - screen["rate"] / plain["rate"])
        same = all(a[k] == b[k] for k in ("output", "predicted_n", "prompt_n", "cache_n",
                                          "draft_n", "draft_n_accepted"))
        print(json.dumps({"order": [a, b], "loss": loss, "parity": same}), flush=True)
        if not same:
            raise ValueError("unmatched pair")
        losses.append(loss)
    rng = random.Random(11)
    samples = sorted(statistics.median(rng.choices(losses, k=count)) for _ in range(10000))
    print(json.dumps({"pairs": count, "median": statistics.median(losses),
                      "ci95": [samples[249], samples[9749]],
                      "pass": count >= 20 and samples[9749] < 1}))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--port", required=True)
    parser.add_argument("--pairs", type=int, default=0)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as root:
        if args.pairs:
            measure(Path(root), args.port, args.pairs)
        else:
            live(Path(root), args.port)
