"""MA04. Verify the three Rust regressions and observe the CLI independently."""

import argparse
import hashlib
import json
import re
import resource
import subprocess
import time
from pathlib import Path

from h00_18_verify import ROOT, emit, sha
from h00_lab import Lab, changes, net, starts
from h00_server import server

CASES = {
    "M06": ("loopback", "prose blocked, zero tool dispatch"),
    "M07": ("loopback", "old binding revoked, text-only reconnect"),
    "M08": ("bytes+scalars", "separate counts, pin revisions and answers"),
}


def result(start, case, profile, build, reason, data, **extra):
    emit(
        case=case,
        profile=profile,
        build=build,
        reason=reason,
        wall_ms=round((time.monotonic() - start) * 1000, 3),
        child_peak_kib=resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss,
        result=hashlib.sha256(data).hexdigest(),
        **extra,
    )


def contracts(out):
    log = (out / "contracts.log").read_text()
    assert "test result: ok." in log
    (path,) = re.findall(
        r"Running unittests src/lib.rs \((target/release/deps/agent-[a-f0-9]+)\)", log
    )
    binary = ROOT / path
    build = sha(binary)
    for case, (profile, reason) in CASES.items():
        (name,) = re.findall(
            rf"test (backend::capability_tests::{case.lower()}_\w+) \.\.\. ok", log
        )
        start = time.monotonic()
        done = subprocess.run(
            [binary, "--exact", name], capture_output=True, check=True, timeout=30
        )
        assert b"1 passed" in done.stdout
        result(
            start,
            case,
            profile,
            build,
            reason,
            done.stdout.split(b"test result:")[0],
            test=name,
            seed=11 if case == "M06" else None,
        )


def doctor(cli):
    start = time.monotonic()
    seen = []
    replies = [
        "MA04",
        "ignored",
        "MA04",
        '{"echo":"MA04"}',
        "MA04",
        [{"name": "echo", "arguments": "{}"}],
    ]
    http = server(replies, seen)
    states = []
    try:
        with Lab() as lab:
            command = [cli, "agent", "doctor", "--port", str(http.server_port)]
            for expected, args in [
                ("unknown", []),
                ("blocked", ["--probe-json"]),
                ("verified", ["--probe-json", "--mode", "isolated-edit"]),
                ("blocked", ["--probe-json", "--no-tools"]),
            ]:
                done, events = lab.run([*command, *args])
                assert done.returncode == 0, done.stderr
                assert not net(events, "external", "name") and not changes(events)
                assert [Path(e["paths"][0]) for e in starts(events)] == [cli]
                assert not lab.sessions.exists()
                engine = json.loads(done.stdout)["engine"]
                report = engine["capabilities"]
                assert (
                    report["schema"] == 1
                    and report["valid_for"] == engine["fingerprint"]
                )
                f = report["features"]
                state = f["json_object"]["backend"]["state"]
                states.append(state)
                assert state == expected and f["json_object"]["enabled"] == (
                    state == "verified"
                )
                assert f["edit"]["enabled"] == ("isolated-edit" in args)
                assert f["tools"]["enabled"] == ("--no-tools" not in args)
                assert len(seen) == 2 * (len(states) - 1)
            for option, value in [("--tokens", "63"), ("--per-call", "31")]:
                done, events = lab.run([*command, "--probe-json", option, value])
                assert done.returncode and "JSON probe requires" in done.stderr
                assert len(seen) == 6 and not changes(events)
            before = len(http.log)
            done, events = lab.run([*command, "--offline", "--probe-json"])
            assert (
                done.returncode
                and len(http.log) == before
                and not lab.sessions.exists()
            )
            assert not net(events, "external", "name", "loopback")
        for first, second in zip(seen[::2], seen[1::2], strict=True):
            assert "tools" not in first and "metadata" not in first
            assert first["max_tokens"] == 32 and not first["stream"]
            assert second == first | {"response_format": {"type": "json_object"}}
    finally:
        http.shutdown()
        http.server_close()
    result(
        start,
        "doctor",
        "observed loopback",
        sha(cli),
        "no writes, child execs or external connections",
        json.dumps(seen).encode(),
        seed=11,
        states=states,
        generations=len(seen),
    )


def reload(cli, srv):
    from h00_card import kernel
    from h00_control_cli import MODEL
    from h00_run_card import ROOM, Server, ready, until, vram

    ready(MODEL)
    start, since, before = time.monotonic(), time.time(), vram()
    with Lab() as lab, Server(lab, srv, MODEL, options=["--offline"]) as worker:

        def inspect():
            p = subprocess.run(
                [cli, "agent", "doctor", "--port", str(worker.port)],
                cwd=lab.project,
                env=lab.env,
                check=True,
                capture_output=True,
                timeout=10,
            )
            engine = json.loads(p.stdout)["engine"]
            assert engine["capabilities"]["valid_for"] == engine["fingerprint"]
            return engine["worker_epoch"], engine["fingerprint"]

        old = inspect()
        assert not worker.health()["loaded"]
        first = worker.answer()
        assert first and worker.health()["loaded"] and inspect() == old
        assert worker.call("/unload", {})[0] == 200 and not worker.health()["loaded"]
        new = inspect()
        assert new[0] == old[0] + 1 and new[1] != old[1]
        assert not kernel(since)
        assert worker.answer() == first and inspect() == new
    assert until(lambda: vram() < before + ROOM, 10) and not kernel(since)
    result(
        start,
        "reload",
        "xtx-35b-q8-65536 HTTP",
        sha(cli),
        "changed epoch, same answer",
        first.encode(),
        seed=None,
        server=sha(srv),
        epochs=[old[0], new[0]],
        vram_mib=[before, vram()],
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--reload", type=Path, metavar="SERVER")
    parser.add_argument("--table", action="store_true")
    args = parser.parse_args()
    out = args.out.resolve()
    if args.table:
        rows = [
            json.loads(line) for line in (out / "cases.jsonl").read_text().splitlines()
        ]
        assert [r["case"] for r in rows] == [*CASES, "doctor", "reload"]
        assert all(r["status"] == "PASS" for r in rows)
        print("# Step 19 · Capability checks\n")
        print(
            "Generated from [the case records](cases.jsonl). Times include process startup.\n"
        )
        print("| Case | Profile | Status | Observation | Wall ms |")
        print("|---|---|---|---|---:|")
        for r in rows:
            print(
                f"| {r['case']} | {r['profile']} | {r['status']} | {r['reason']} | {r['wall_ms']} |"
            )
    elif args.reload:
        reload(out / "candidate", args.reload.resolve())
    else:
        contracts(out)
        doctor(out / "candidate")


if __name__ == "__main__":
    main()
