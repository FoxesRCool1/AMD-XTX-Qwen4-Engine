"""Verify MA03 test executables and both model runs. Any missing case fails the run."""

import hashlib
import json
import re
import resource
import subprocess
import sys
import time
from pathlib import Path

from h00_golden import render

ROOT = Path(__file__).resolve().parents[2]
DATA = ROOT / "bench/results/H00-20261216"
TURN = ROOT / "crates/agent/tests/ma03/turn.json"
PROFILES = ["engine", "prefix", "bytes+scalars", "server", "unknown"]


def sha(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def emit(**row):
    print(json.dumps({"status": "PASS", **row}), flush=True)


def contracts(out):
    test_log = (out / "contracts.log").read_text()
    binary = (
        ROOT
        / re.search(
            r"Running unittests src/lib.rs \((target/release/deps/agent-[a-f0-9]+)\)",
            test_log,
        )[1]
    )
    build = sha(binary)
    for i, profile in enumerate(PROFILES, start=1):
        case = f"M{i:02d}"
        (name,) = re.findall(
            rf"test (backend::registration_tests::{case.lower()}_\w+) \.\.\. ok",
            test_log,
        )
        start = time.monotonic()
        done = subprocess.run(
            [binary, "--exact", name], capture_output=True, check=True
        )
        assert b"1 passed" in done.stdout
        emit(
            case=case,
            test=name,
            build=build,
            seed=None,
            profile=profile,
            wall_ms=round((time.monotonic() - start) * 1000, 3),
            child_peak_kib=resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss,
            result=hashlib.sha256(done.stdout.split(b"test result:")[0]).hexdigest(),
        )


def main(out, model):
    contracts(out)
    cli = out / "candidate"
    reference = ROOT / "target/step17/candidate"
    old = json.loads(reference.with_suffix(".json").read_text())["sessions"]
    new = json.loads(cli.with_suffix(".json").read_text())["sessions"]
    assert old == new and len(new) == 15
    turns = [r for s in new.values() for r in s["rendered"]]
    assert len(turns) == 35 and all(
        "ids_sha256" in row and "prompt_sha256" in row for row in turns
    )
    emit(
        case="sessions",
        profile="engine",
        build=sha(cli),
        reference=sha(reference),
        sessions=len(new),
        requests=len(turns),
        result=sha(cli.with_suffix(".json")),
    )
    req = json.loads(TURN.read_text())
    for name in ["turn", "two-images"]:
        if name == "two-images":
            req["messages"][3]["content"][:0] = [
                {
                    "type": "image_url",
                    "image_url": {"url": "data:image/png;base64,AA=="},
                }
                for _ in range(2)
            ]
        expected = render(reference, req, model, {})
        got = render(cli, req, model, {})
        assert expected == got and got["tokens"] > 0
        emit(
            case=name,
            profile="engine-render",
            build=sha(cli),
            reference=sha(reference),
            **got,
        )
    native = json.loads((out / "native.jsonl").read_text())
    base = json.loads((DATA / "step17/native.jsonl").read_text())
    info, cpu = map(json.loads, (out / "27b.jsonl").read_text().splitlines())
    assert info["profile"]["template_sha256"] == cpu["template_sha256"]
    assert native["build"] == sha(out / "native") and cpu["build"] == sha(cli)
    for row in [native, cpu]:
        assert row["status"] == "PASS" and row["result"] == base["result"]
        emit(**row)


def table(path):
    rows = [json.loads(line) for line in path.read_text().splitlines()]
    names = [f"M{i:02d}" for i in range(1, 6)] + [
        "sessions",
        "turn",
        "two-images",
        "native-stream",
        "messages-cpu",
    ]
    assert [r["case"] for r in rows] == names and all(
        r["status"] == "PASS" for r in rows
    )
    print("# Step 18 · Adapter checks\n")
    print(
        "Generated from [the individual results](cases.jsonl). Times include process startup.\n"
    )
    print("| Case | Profile | Status | Tokens | Wall ms | Result or ID hash prefix |")
    print("|---|---|---|---:|---:|---|")
    for row in rows:
        digest = (row.get("result") or row["ids_sha256"])[:12]
        print(
            f"| {row['case']} | {row['profile']} | {row['status']} | {row.get('tokens', '—')} | {row.get('wall_ms', '—')} | `{digest}` |"
        )


if __name__ == "__main__":
    if sys.argv[1] == "--table":
        table(Path(sys.argv[2]))
    else:
        main(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
