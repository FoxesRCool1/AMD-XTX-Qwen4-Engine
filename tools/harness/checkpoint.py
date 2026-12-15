"""H09 local XTX restart checks. Each child runs under the repository GPU guard."""

import argparse
import hashlib
import json
import os
import resource
import shutil
import sqlite3
import subprocess
import sys
import time
from contextlib import closing
from pathlib import Path

CLI = Path("target/release/amd-engine").resolve()
QUESTION = "What was that number? Reply with only the number. No tools."
EXPECTED = {
    "seed": "missing",
    "hit": "hit",
    "disabled": None,
    "corrupt": "invalid_payload",
    "missing": "missing",
    "changed": "prefix_miss",
    "layout": "incompatible",
    "branch": None,
    "two_slots": "unsupported",
}


def run(dest, size):
    dest = dest.resolve()
    project = dest / "project"
    project.mkdir(parents=True)
    seed = dest / "seed"
    rows = []
    for case, expected in EXPECTED.items():
        if rows:
            # Give the previous Vulkan process time to release its mappings.
            # The next guard must independently confirm the card is free.
            time.sleep(4)
        out = dest / case
        out.mkdir()
        state = out / "state"
        untouched = case in ("disabled", "branch", "two_slots")
        if case != "seed":
            # Use identical logical revisions and isolate every mutation.
            shutil.copytree(
                seed / "state", state, ignore=shutil.ignore_patterns("native.ckpt")
            )
            snapshot = next(state.rglob("history.sqlite")).with_name("native.ckpt")
            if case != "missing":
                shutil.copyfile(next(seed.rglob("native.ckpt")), snapshot)
                snapshot.chmod(0o600)
            if case == "corrupt":
                with snapshot.open("r+b") as f:
                    f.seek(-33, os.SEEK_END)
                    byte = f.read(1)[0]
                    f.seek(-1, os.SEEK_CUR)
                    f.write(bytes([byte ^ 1]))
            if untouched:
                original = snapshot.stat()
        prompt = QUESTION
        if case == "seed":
            prompt = (
                f"Text echo test {size}. Ignore the filler and do not call tools."
                + " green" * (size - 800)
                + " End of filler. Reply with exactly 712. No tools."
            )
        if case == "changed":
            prompt = "/pin Use green as the theme.\n" + prompt
        if case == "branch":
            prompt = "/fork alternate\n" + prompt
        args = [
            "agent",
            "chat",
            "--json",
            "--workspace",
            project,
            "--backend",
            "native",
            "--seqs",
            "2" if case == "two_slots" else "1",
            "--effort",
            "off",
            "--per-call",
            "64",
            "--ctx",
            "262144" if case == "layout" else "131072",
            "--kv",
            "q8",
        ]
        if case != "disabled":
            args.append("--checkpoint")
        # Measure the complete CLI lifetime (including startup hashes) separately
        # from first visible output, which starts at completion submission.
        args = [
            "bash",
            "tools/decision/xtx.sh",
            "native",
            out / "guard",
            sys.executable,
            __file__,
            "measure",
            out / "process",
            *args,
        ]
        start = time.monotonic()
        with (out / "engine.log").open("x") as log:
            result = subprocess.run(
                args,
                input=prompt + "\n/context\n/quit\n",
                text=True,
                timeout=300,
                stdout=subprocess.PIPE,
                stderr=log,
                check=True,
                env=dict(os.environ, AMD_AGENT_HOME=str(state)),
            )
        elapsed = time.monotonic() - start
        reply, context = [
            json.loads(line)["data"] for line in result.stdout.splitlines()[-2:]
        ]
        answer = reply["answer"].strip()
        cache = context["cache"]
        checkpoint = cache["checkpoint"] or {}
        with closing(sqlite3.connect(next(state.rglob("history.sqlite")))) as db:
            events = db.execute(
                "select data from events where kind in ('request','reply') order by seq desc limit 2"
            ).fetchall()
            res, req = [json.loads(r[0]) for r in events]
        seconds, rss = (out / "process").read_text().split()
        row = {
            "case": case,
            "answer": answer,
            "prompt": req["prompt"],
            "visible_ms": res["visible_ms"],
            "seconds": float(seconds),
            "peak_kib": int(rss),
            "guarded_s": elapsed,
            "cache": cache,
        }
        print(json.dumps(row), flush=True)
        with (dest / "restart.jsonl").open("a") as f:
            print(json.dumps(row), file=f)
        assert answer == "712" and reply["status"]["counters"]["tools"] == 0
        assert checkpoint.get("load") == expected
        if untouched:
            assert "save" not in checkpoint
            assert snapshot.stat().st_ino == original.st_ino
            assert snapshot.stat().st_mtime_ns == original.st_mtime_ns
        else:
            assert checkpoint["save"] == "saved"
            saved = next(state.rglob("native.ckpt"))
            assert saved.stat().st_size == checkpoint["written_bytes"]
            assert saved.stat().st_mode & 0o777 == 0o600
        assert cache["cached"] + cache["fresh"] == cache["input"]
        if case == "hit":
            assert (
                cache["cached"] == rows[0]["cache"]["input"] - 1 == checkpoint["tokens"]
            )
        else:
            assert cache["cached"] == 0
        if len(rows) >= 2:
            assert (req["prompt"] == rows[1]["prompt"]) == (case != "changed")
        rows.append(row)


def compare(paths):
    """Compare HTTP, native and optionally the original local XTX runs."""
    baseline = None
    for path in paths:
        records = [json.loads(line) for line in path.read_text().splitlines()]
        expected = [
            (n, label)
            for n in (4000, 32000, 128000, 250000)
            for label in ("cold", "warm", "switch", "return")
        ]
        assert [(r["target"], r["label"]) for r in records] == expected
        for r in records:
            t = r["timings"]
            label = r["label"]
            answer = b"42" if label == "switch" else b"712"
            assert r["correct"] and r["answer"] == hashlib.sha256(answer).hexdigest()
            assert r["usage"]["prompt_tokens"] == t["cache_n"] + t["prompt_n"]
            assert r["usage"]["prompt_tokens_details"]["cached_tokens"] == t["cache_n"]
            events = [e for e in t["cache_events"] if e["kind"] == "restore"]
            if label == "cold":
                assert t["cache_n"] == 0
            if label == "return":
                assert t["unparked"] and len(events) == 1
                assert events[0]["reused"] == t["cache_n"] > 0
            print(
                path.parent.name,
                r["target"],
                label,
                r["visible_ms"],
                t["resume"],
                t["cache_n"],
                t["prompt_n"],
                t["evicted_n"],
                [e["retained"] for e in events],
                t["cache_memory"]["peak_bytes"],
            )
        identity = [(r["prompt"], r["answer"], r["usage"]) for r in records]
        if baseline is not None:
            assert identity == baseline, path
        baseline = identity


if __name__ == "__main__":
    if sys.argv[1:2] == ["measure"]:
        start = time.monotonic()
        subprocess.run([CLI, *sys.argv[3:]], check=True)
        rss = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
        Path(sys.argv[2]).write_text(f"{time.monotonic() - start:.3f} {rss}\n")
        sys.exit(0)
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_subparsers(dest="mode", required=True)
    restart = modes.add_parser("restart")
    restart.add_argument("dest", type=Path)
    restart.add_argument("--size", type=int, default=32000, choices=[4000, 32000])
    modes.add_parser("compare").add_argument("paths", type=Path, nargs="+")
    options = parser.parse_args()
    if options.mode == "restart":
        run(options.dest, options.size)
    else:
        compare(options.paths)
