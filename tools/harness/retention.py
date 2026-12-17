"""Exercise history retention with replay and optional live model recall."""

import argparse
import json
import os
import sqlite3
import subprocess
import time
from contextlib import closing
from pathlib import Path


def fixture(binary, root, env):
    # The answer is present only in an old assistant response, never a user
    # instruction, attachment, pin, filename or later tool output.
    source = "".join(f"row_{i} = 'ordinary project data {i}'\n" for i in range(1200))
    (root / "data.py").write_text(source)
    responses = []

    def answer(text):
        responses.append({"choices": [{"message": {"content": text}, "finish_reason": "stop"}],
                          "usage": {"completion_tokens": 10}})

    answer("I chose the project codename MAPLE-472.")
    for i in range(12):
        args = {"path": "data.py", "start": i * 100 + 1}
        call = {"id": f"read{i}", "function": {"name": "read_range", "arguments": json.dumps(args)}}
        responses.append({"choices": [{"message": {"tool_calls": [call]}, "finish_reason": "tool_calls"}],
                          "usage": {"completion_tokens": 10}})
    answer("All twelve ranges have been inspected.")
    replay = root.parent / "replay.json"
    replay.write_text(json.dumps(responses))
    commands = ["Choose a project codename.", "Inspect data.py in batches of 100 lines.", "/recall"]
    rows = chat(binary, root, env, ["--replay", str(replay)], commands)
    return rows[-1]["data"]["messages"]


def chat(binary, root, env, flags, commands):
    result = subprocess.run(
        [binary, "agent", "chat", "--json", "--workspace", root, "--effort", "off",
         "--per-call", "128", *flags],
        env=env, input="\n".join(commands) + "\n", text=True, capture_output=True, timeout=150,
        check=False,
    )
    if result.returncode:
        raise RuntimeError(result.stderr[-1200:])
    rows = [json.loads(line) for line in result.stdout.splitlines()]
    assert len(rows) == len(commands)
    return rows


def collect_history(binary, root, env, original, source):
    def call(*args):
        cmd = [binary, "agent", *args, "--workspace", root, "--json"]
        return json.loads(subprocess.check_output(cmd, env=env))["data"]

    objects = next(Path(env["AMD_AGENT_HOME"]).rglob("objects"))

    def size():
        with closing(sqlite3.connect(objects.parent / "history.sqlite")) as db:
            packed = db.execute("select total(length(body)) from state_objects").fetchone()[0]
        return int(packed) + sum(f.stat().st_size for f in objects.iterdir() if f.is_file())

    before = size()
    current = call("recall")
    args = ["gc", "--keep", "2"]
    plan = call(*args)
    assert size() == before and not plan["applied"]
    result = call(*args, "--apply")
    after = size()
    assert result == {**plan, "applied": True}
    assert before - after == result["unused_bytes"] > 0
    assert call(*args)["unused_objects"] == 0
    assert call("recall") == current
    assert call("recall", "compact")["messages"] == original
    call("restore", str(source))
    assert call("recall")["messages"] == original
    return {**result, "before_bytes": before, "after_bytes": after,
            "restored_messages": len(original)}


def run(binary, dest, backend, baseline, collect=False):
    if collect:
        if baseline or backend != "replay":
            raise ValueError("--collect needs the current CLI and replay")
        # A collection experiment may only use its own new, disposable session.
        dest.mkdir(parents=True, exist_ok=False)
    root = dest.resolve() / "project"
    root.mkdir(parents=True)
    env = dict(os.environ, AMD_AGENT_HOME=str(root.parent / "state"))
    original = fixture(binary, root, env)
    commands = ["/compact", "/recall"]
    if not baseline:
        commands.append("/recall compact")
    if backend != "replay":
        commands.append("What project codename did you choose earlier? Reply only with the codename. "
                        "If it is missing, reply UNKNOWN. No tools.")
    flags = ["--backend", backend, "--port", "18971"]
    if backend == "replay":
        flags = ["--replay", str(root.parent / "replay.json")]
    start = time.monotonic()
    rows = chat(binary, root, env, flags, commands)
    info = rows[0]["data"]["last"]
    remaining = rows[1]["data"]["messages"]
    retained = any("MAPLE-472" in m.get("content", "") for m in remaining)
    assert [m for m in original if m["role"] == "user"] == [m for m in remaining if m["role"] == "user"]
    if not baseline:
        assert rows[2]["data"]["messages"] == original
        assert retained
    report = {"backend": backend, "seconds": time.monotonic() - start, "retained": retained,
              "before": info["before"], "after": info["after"], "prefix": info["common_prefix"],
              "compaction_ms": info["elapsed_ms"], "probes": info.get("probes")}
    if collect:
        report["collection"] = collect_history(binary, root, env, original, info["source"])
    if backend != "replay":
        report["answer"] = rows[-1]["data"]["answer"].strip()
        report["correct"] = report["answer"] == "MAPLE-472"
    (root.parent / "result.json").write_text(json.dumps(report, indent=2))
    print(report)
    if backend != "replay" and not baseline and not report["correct"]:
        raise AssertionError("Model did not recall the project codename")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary")
    parser.add_argument("dest", type=Path)
    parser.add_argument("--backend", choices=["native", "http", "replay"], default="replay")
    parser.add_argument("--baseline", action="store_true")
    parser.add_argument("--collect", action="store_true", help="test GC on a fresh replay session")
    args = parser.parse_args()
    run(args.binary, args.dest, args.backend, args.baseline, args.collect)
