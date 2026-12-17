"""Measure live warm turns and replay the check workload without a model."""

import argparse
import hashlib
import json
import os
import sqlite3
import subprocess
import sys
import time
import urllib.request
from contextlib import closing
from pathlib import Path

DEPTHS = (4000, 32000, 128000)
SIZES = (100, 5000, 20000)
REPEATS = 5


def project(root, files):
    root.mkdir()
    (root / "test_answer.py").write_text(
        "import unittest\nclass Test(unittest.TestCase):\n"
        "    def test_answer(self): self.assertEqual(6 * 7, 42)\n"
    )
    for n in range(1, files):
        path = root / f"src{n // 100:03}/file{n:05}.rs"
        path.parent.mkdir(exist_ok=True)
        path.write_text(f"// {n:05} " + "x" * 1014 + "\n")


def replay(path, repeats):
    def frame(msg):
        reason = "tool_calls" if "tool_calls" in msg else "stop"
        return {
            "choices": [{"message": msg, "finish_reason": reason}],
            "usage": {"completion_tokens": 2},
        }

    frames = [frame({"content": "712"})]
    for i in range(repeats):
        call = {"id": str(i), "function": {"name": "run_check", "arguments": "{}"}}
        frames += [frame({"tool_calls": [call]}), frame({"content": "PASS"})]
    path.write_text(json.dumps(frames))
    return ["--replay", path]


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def packed_bytes(history):
    from session_state import has_pack

    with closing(sqlite3.connect(history.as_uri() + "?mode=ro", uri=True)) as db:
        if not has_pack(db):
            return 0
        return db.execute("select coalesce(sum(length(body)),0) from state_objects").fetchone()[0]


def cell(cli, dest, files, depth, *, host=False, repeats=REPEATS):
    dest = dest.resolve()
    dest.mkdir()
    root = dest / "project"
    project(root, files)
    transport = replay(dest / "frames", repeats) if host else ["--port", "18971"]
    cmd = [
        cli,
        "agent",
        "chat",
        "--json",
        "--workspace",
        root,
        "--effort",
        "off",
        "--per-call",
        "256",
        "--rounds",
        "4",
        "--seed",
        "11",
        "--reference",
        "--stable-tool-results",
        "--check",
        "python",
        *transport,
    ]
    pad = depth - 800 if not host else min(depth, 120000) // 6
    initial = (
        f"Document {depth} for repository {files}. Ignore filler."
        + " green" * pad
        + " End of filler. Reply only 712. No tools."
    )
    commands = [initial] + [
        f"Verification {i}. Call run_check once now, even if already checked. "
        "Use no other tools. Then reply only PASS or FAIL."
        for i in range(1, repeats + 1)
    ]
    with (
        (dest / "agent.log").open("x") as log,
        (dest / "turns.jsonl").open("x") as out,
        subprocess.Popen(
            cmd,
            env=dict(os.environ, AMD_AGENT_HOME=str(dest / "state")),
            text=True,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=log,
        ) as p,
    ):

        def ask(line):
            start = time.perf_counter_ns()
            print(line, file=p.stdin, flush=True)
            data = p.stdout.readline()
            wall = (time.perf_counter_ns() - start) / 1e6
            row = json.loads(data)
            if "error" in row:
                raise RuntimeError(row["error"])
            return row, wall

        ask("/tree")  # Exclude process startup and snapshot capture.
        (history,) = dest.glob("state/**/history.sqlite")
        objects = history.parent / "objects"
        before = set(objects.iterdir())
        prior = packed_bytes(history)
        for turn, line in enumerate(commands):
            row, wall = ask(line)
            after = set(objects.iterdir())
            packed = packed_bytes(history)
            record = {
                "turn": turn,
                "commit": row["commit"],
                "wall_ms": wall,
                "answer": row["data"]["answer"],
                "object_bytes": packed - prior + sum(
                    f.stat().st_size for f in after - before if f.is_file()
                ),
            }
            print(json.dumps(record), file=out, flush=True)
            before, prior = after, packed
        p.stdin.close()
        if p.wait(timeout=30):
            raise RuntimeError("agent failed")
    return history


def timelines(history):
    with closing(sqlite3.connect(history)) as db:
        return [
            json.loads(data)
            for (data,) in db.execute("select data from round_timings order by seq")
        ]


def warmup(dest):
    gpu = Path("/sys/class/drm/card1/device")

    def sample():
        return {
            key: (gpu / key).read_text().strip()
            for key in (
                "mem_info_vram_used",
                "mem_info_gtt_used",
                "power_dpm_force_performance_level",
            )
        }

    request = {
        "model": "amd-engine",
        "messages": [
            {"role": "user", "content": Path("bench/workloads/novel.txt").read_text()}
        ],
        "max_tokens": 64,
        "cache_prompt": False,
        "temperature": 1.0,
        "top_p": 0.95,
        "top_k": 20,
        "seed": 1,
    }
    start = sample()
    url = "http://127.0.0.1:18971/v1/chat/completions"
    req = urllib.request.Request(
        url, json.dumps(request).encode(), {"Content-Type": "application/json"}
    )
    with urllib.request.urlopen(req, timeout=120) as response:
        row = json.load(response)
    if (
        row["timings"]["cache_n"]
        or sample()["power_dpm_force_performance_level"] != "high"
    ):
        raise RuntimeError("unexpected warmup")
    dest.write_text(
        json.dumps({"before": start, "after": sample(), "usage": row["usage"]})
    )


def schedule(arms, sweep=None):
    """Keep the other arm's setup out of the server's parked sequences."""
    from itertools import product

    for n, (depth, files) in enumerate(product(DEPTHS, SIZES)):
        order = arms[:: 1 if n % 2 == 0 else -1]
        for arm in order if sweep is None else [order[sweep]]:
            yield depth, files, arm


def matrix(root, dest, arms, host, sweep=None):
    for depth, files, arm in schedule(arms, sweep):
        tag = f"{depth}-{files}-{arm}"
        print(tag, flush=True)
        if not host:
            warmup(dest / (tag + "-warmup.json"))
        history = cell(root / f"{arm}-cli", dest / tag, files, depth, host=host)
        with closing(sqlite3.connect(history)) as db:
            rows = db.execute(
                "select json_extract(data,'$.usage.prompt_tokens'),"
                "json_extract(data,'$.usage.prompt_tokens_details.cached_tokens') "
                "from events where kind='reply'"
            ).fetchall()
            checks = db.execute(
                "select count(*) from events where kind='tool_end' "
                "and json_extract(data,'$.output.passed')=1"
            ).fetchone()[0]
        print(rows, checks, "passed checks", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("dest", type=Path)
    parser.add_argument("arms", nargs="+", choices=["before", "timed", "after"])
    parser.add_argument("--host", action="store_true")
    parser.add_argument("--inside", type=int, help=argparse.SUPPRESS)
    args = parser.parse_args()
    root, dest = args.root, args.dest
    if len(set(args.arms)) != len(args.arms):
        parser.error("duplicate arm")
    if args.inside is not None:
        if os.environ.get("DECISION_SERVER") != str(root / "server"):
            raise ValueError("use the XTX guard")
        matrix(root, dest, args.arms, False, args.inside)
        return
    dest.mkdir()
    files = [root / f"{a}-cli" for a in args.arms] + [root / "server", Path(__file__)]
    manifest = {f.name: digest(f) for f in files}
    (dest / "build.json").write_text(json.dumps(manifest, indent=2))
    if args.host:
        matrix(root, dest, args.arms, True)
    else:
        import cohort_speed

        since = int(time.time())
        for sweep in range(len(args.arms)):
            cohort_speed.guarded(
                root / "server",
                dest / f"guard-{sweep}",
                [
                    sys.executable,
                    __file__,
                    root,
                    dest,
                    *args.arms,
                    "--inside",
                    str(sweep),
                ],
                since,
                PF_MAX_TOK="1024",
                KV_HOT="65536",
            )
    if manifest != {f.name: digest(f) for f in files}:
        raise ValueError("changed build")


if __name__ == "__main__":
    os.umask(0o077)
    main()
