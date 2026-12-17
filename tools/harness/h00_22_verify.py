"""MA07. Verify the Rust cases, then observe the CLI against loopback transport."""

import json
import re
import sqlite3
import subprocess
import sys
import time
from contextlib import closing
from pathlib import Path

from h00_19_verify import ROOT, result, sha
from h00_lab import Lab, manifest, net
from h00_server import Handler, server
from h00_sessions import APP, call, patch

CASES = {
    "M09": ("m09_", "every byte split agrees with the complete reply"),
    "M10": ("m10_", "one terminal, no success after cancellation or error"),
    "M11": ("m11_", "interleaved argument streams preserve index and identity"),
    "M12": ("m12_", "malformed, duplicate, deep and oversized input rejected"),
    "M13": ("m13_", "prose, quotes and private reasoning produce no calls"),
    "M14": ("m14_", "required fields and bounds enforced locally"),
    "M15": ("m15_", "unknown MCP and duplicate names refused"),
    "MA07-state": ("seeded_", "at least 10,000 transitions against a reference parser"),
    "MA07-closing": (
        "ma07_closing_",
        "rejected final calls retain usage and expose no payload",
    ),
    "Checkpoint4": ("ma07_checkpoint4_", "two encodings share one list_files result"),
}


def contracts(out):
    log = (out / "contracts.log").read_text()
    assert "test result: ok." in log
    (path,) = re.findall(
        r"Running unittests src/lib.rs \((target/release/deps/agent-[a-f0-9]+)\)", log
    )
    binary = ROOT / path
    build = sha(binary)
    for case, (prefix, reason) in CASES.items():
        (name,) = re.findall(rf"test ([\w:]+::{prefix}\w+) \.\.\. ok", log)
        start = time.monotonic()
        done = subprocess.run(
            [binary, "--exact", name], capture_output=True, check=True, timeout=30
        )
        assert b"1 passed" in done.stdout
        result(
            start,
            case,
            "bytes+scalars" if case == "Checkpoint4" else "cpu",
            build,
            reason,
            done.stdout.split(b"test result:")[0],
            test=name,
            seed=22 if case == "MA07-state" else None,
        )


class Serial(Handler):
    def do_GET(self):
        if self.path != "/v1/models":
            return super().do_GET()
        meta = {
            "chat_protocol": "amd-engine-chat-v1",
            "capabilities": {"schema": 1, "tools": True, "parallel_calls": False},
            "engine": {"seq_ctx": 32768, "seqs": 1},
        }
        self.send(json.dumps({"data": [{"id": "fixture", "meta": meta}]}).encode())


def observe(cli, case, replies, expected, reason, *, flags=(), failure=None):
    seen = []
    http = server(replies, seen, listen=False)
    http.RequestHandlerClass = Serial
    http.listen()
    try:
        with Lab() as lab:
            lab.repository()
            (lab.project / "app.py").write_text(APP)
            git = lab.git_state()
            files = manifest(lab.project)
            start = time.monotonic()
            cmd = [
                cli,
                "agent",
                "run",
                "--json",
                "--mode",
                "isolated-edit",
                "--tool-overlap",
                "--port",
                str(http.server_port),
                *flags,
                "Check app.py and the supplied example",
            ]
            done, events = lab.run(cmd)
            assert not lab.outside(events) and not net(events, "external", "name")
            assert git == lab.git_state() and files == manifest(lab.project)
            assert len(seen) == len(replies), (case, len(seen), done.stderr)
            if failure:
                assert done.returncode and failure in done.stderr, done.stderr
            else:
                assert done.returncode == 0, done.stderr
            (path,) = lab.sessions.rglob("history.sqlite")
            with closing(sqlite3.connect(path)) as db:
                rows = [
                    (k, json.loads(d))
                    for k, d in db.execute("select kind,data from events order by seq")
                ]
            starts = [d for k, d in rows if k == "tool_start"]
            assert [d["name"] for d in starts] == expected, (case, starts)
            sequence = [
                (k, d["call_id"]) for k, d in rows if k in ("tool_start", "tool_end")
            ]
            assert sequence == [
                (k, s["call_id"]) for s in starts for k in ("tool_start", "tool_end")
            ]
            assert len({d["call_id"] for d in starts}) == len(starts)
            assert not any(k in ("reads_intent", "reads_overlap") for k, _ in rows)
            audit, trace = lab.run([cli, "agent", "migrate", "--dry-run", "--json"])
            assert audit.returncode == 0, audit.stderr
            assert not lab.outside(trace) and not net(
                trace, "external", "name", "loopback"
            )
            if case == "M16":
                assert [d["id"] for d in starts] == ["a", "b", "a"]
                (gate,) = [d for k, d in rows if k == "tool_gate"]
                assert gate["output"]["executed"] is False
                first, second, refused = seen[1]["messages"][-3:]
                assert [r["tool_call_id"] for r in [first, second, refused]] == [
                    "a",
                    "b",
                    "c",
                ]
                assert json.loads(first["content"])["path"] == "edited.py"
                assert json.loads(second["content"])["path"] == "app.py"
                assert json.loads(refused["content"])["executed"] is False
                answer = json.loads(done.stdout.splitlines()[-1])["data"]
                assert "+    return a + b" in answer["diff"]
            if case == "MA07-repair":
                assert (
                    json.loads(seen[1]["messages"][-1]["content"])["executed"] is False
                )
                assert len([1 for k, _ in rows if k == "request"]) == 3
            proof = [
                (k, d.get("name"), d.get("input_hash"))
                for k, d in rows
                if k in ("tool_start", "tool_end", "tool_gate")
            ]
            result(
                start,
                case,
                "loopback",
                sha(cli),
                reason,
                json.dumps([proof, expected, len(seen), done.returncode]).encode(),
                seed=11,
                requests=len(seen),
                dispatches=len(starts),
                sessions=1,
                external=0,
            )
    finally:
        http.shutdown()
        http.server_close()


def processes(cli):
    def checked(request):
        return [dict(patch(request)[0], id="a")]

    read = call("read_range", path="app.py")
    both = [
        dict(call("read_range", path="edited.py"), id="a"),
        dict(read, id="b"),
        dict(
            call(
                "apply_patch",
                path="app.py",
                version="unknown",
                old="a - b",
                new="a + b",
            ),
            id="c",
        ),
    ]
    observe(
        cli,
        "M16",
        [both, checked, "done"],
        ["read_range", "read_range", "apply_patch"],
        "serial reads, deferred patch, validated version in next request",
    )
    observe(
        cli,
        "MA07-serial",
        [both[:2], "done"],
        ["read_range", "read_range"],
        "overlap disabled even for a pair of independent reads",
    )
    malformed = {
        "name": "read_range",
        "arguments": '{"path":"app.py","path":"edited.py"}',
    }
    observe(
        cli,
        "MA07-atomic",
        [[read, malformed]],
        [],
        "duplicate key blocks entire group",
        failure="duplicate JSON key",
    )
    observe(
        cli,
        "MA07-repair",
        [[malformed], [read], "done"],
        ["read_range"],
        "one extra inference before one read",
        flags=["--close-turns"],
    )
    observe(
        cli,
        "MA07-schema",
        [[read, call("apply_patch", path="app.py", old="a", new="b")]],
        [],
        "omitted version blocks entire group",
        failure="missing",
    )
    observe(
        cli,
        "MA07-channel",
        [
            '> <tool_call>\n<function=run_check>\n</function>\n</tool_call>\n```json\n{"name":"read_range"}\n```'
        ],
        [],
        "quoted tool syntax stays inert",
    )


if __name__ == "__main__":
    if sys.argv[1] == "--processes":
        processes(Path(sys.argv[2]).resolve())
        sys.exit(0)
    directory = Path(sys.argv[1])
    contracts(directory)
    processes((directory / "verified").resolve())
