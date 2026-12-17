#!/usr/bin/env python3
"""Step 10. Run against a pair of existing binaries. No downloads or external servers."""

import argparse
import contextlib
import json
import pathlib
import re
import sys

from h00_checks import check, finish
from h00_control_cli import MODEL, quiet
from h00_lab import Lab
from h00_queue import client, expect
from h00_server import Cut, server
from h00_sessions import call
from h00_status_cases import settings, stopped

STATES = {
    "unloaded": {"loaded": False},
    "loaded": {},
    "busy": {"pending": 2},
    "asleep": {"asleep": True, "loaded": False},
    "stopped": {"status": "stopped", "loaded": False},
    "load refused": {"load_refused": True, "loaded": False},
    "unknown": {"pending": "bad"},
}


@contextlib.contextmanager
def endpoint(replies=()):
    http = server(list(replies), [])
    try:
        yield http
    finally:
        http.shutdown()
        http.server_close()


def agent(lab, cli, http, command, *args, lines="", code=0):
    port = http.server_port
    cmd = [
        str(cli),
        "agent",
        command,
        "--session",
        "test",
        "--port",
        str(port),
        "--workspace",
        str(lab.project),
        *args,
    ]
    done, events = lab.run(cmd, lines)
    assert done.returncode == code, (done.returncode, done.stderr[-350:])
    if any(e.get("scope") == "loopback" for e in events):
        quiet(lab, events, port)
    else:
        assert not lab.outside(events)
    return done.stdout


def health(cli):
    with endpoint() as http:
        for state, fields in STATES.items():
            with check(f"T17 doctor and terminal, {state}") as row, Lab() as lab:
                http.log.clear()
                http.health = {"status": "ok", "pending": 0, "loaded": True} | fields
                config = json.loads(agent(lab, cli, http, "doctor"))["engine"]
                row["probe"] = config.get("availability")
                assert row["probe"]["state"] == state if row["probe"] else False
                assert row["probe"]["inference"] == "untested"
                with client(lab, cli, http.server_port) as term:
                    expect(term, "probe " + state)
                row["paths"] = [s for _, _, s in http.log]
                assert row["paths"] == ["/v1/models", "/health"] * 2 and not http.seen


def terminal(cli):
    with endpoint() as http:
        for ascii_only in [True, False]:
            with (
                check(f"T20 cursor after resize and paste, ASCII={ascii_only}") as row,
                Lab() as lab,
            ):
                extra = ["--ascii"] if ascii_only else []
                with client(lab, cli, http.server_port, *extra) as term:
                    expect(term, "fixture")
                    term.send("\x1b[200~a\u0301b\u0301c\u0301\t\x1b[31m水\x1b[201~")
                    expect(term, "[31m")
                    term.resize(6, 2)
                    term.until("\x1b[1;1H")
                    term.until("\x1b[2;1H")
                    small = expect(term, "|" if ascii_only else "▏", 1)
                    assert not re.search(rb"\x1b\[[0-9;]*m", small)
                    term.resize(112, 25)
                    expect(term, "fixture")
                    term.send("\x7fZ")
                    wide = expect(term, "[31mZ" + ("|" if ascii_only else "▏"))
                    assert b"\x1b[31m" not in wide
                    if ascii_only:
                        assert wide.isascii()
                    row["edited"] = True
                    term.send(
                        "\x15"
                        + (
                            "a\u0301b\u0301"
                            if ascii_only
                            else "\x1b[200~a\tbc\x1b[201~"
                        )
                    )
                    expect(term, "a?b?|" if ascii_only else "a bc▏")
                    term.resize(6 if ascii_only else 7, 2)
                    term.until("\x1b[2;1H")
                    expect(term, "|" if ascii_only else "▏", 1)
        with check("T20 control bytes from tool output and model"), Lab() as lab:
            (lab.project / "sample.txt").write_text("mark\x1b]2;changed\x07\x1b[2Jend")
            http.replies.extend(
                [
                    [call("read_range", path="sample.txt")],
                    "model\x1b]2;changed\x07\x1b[2Jend",
                ]
            )
            with client(lab, cli, http.server_port) as term:
                expect(term, "fixture")
                term.send("read\r")
                data = expect(term, "Turn finished")
                term.send("\x0f")
                expect(term, "read_range")
                term.send("\r")
                data += expect(term, "mark")
                data += expect(term, "fixture")
                assert (
                    b"\x1b]" not in data
                    and b"\x07" not in data
                    and b"\x1b[2J" not in data
                )
                term.send("\x1b")
                expect(term, "Turn finished")


def evidence(cli):
    with endpoint() as http:
        for change in ("failure", "zero tests", "files", "HEAD", "same"):
            with check("T21 current check, " + change) as row, Lab() as lab:
                test = lab.project / "test_a.py"
                if change != "zero tests":
                    test.write_text(
                        f"import unittest\nclass Test(unittest.TestCase):\n def test_a(self): self.assertTrue({change != 'failure'})\n"
                    )
                if change == "HEAD":
                    lab.git("init", "-q")
                    lab.git("add", "test_a.py")
                    lab.git(
                        "-c",
                        "user.name=A",
                        "-c",
                        "user.email=a@example.org",
                        "commit",
                        "-qm",
                        "start",
                    )
                value = json.loads(
                    agent(lab, cli, http, "check", "--check", "python", "--json")
                )["data"]
                row["exit"] = value.get("exit")
                if change == "zero tests":
                    assert not value["valid"] and not value["passed"]
                else:
                    assert value.get("exit") == int(change == "failure"), value
                if change == "files":
                    test.write_text("changed=True\n")
                if change == "HEAD":
                    lab.git(
                        "-c",
                        "user.name=A",
                        "-c",
                        "user.email=a@example.org",
                        "commit",
                        "--allow-empty",
                        "-qm",
                        "new",
                    )
                status = json.loads(agent(lab, cli, http, "status", "--json"))["data"]
                result = {"failure": "check failed", "same": "check passed"}.get(
                    change, "unverified"
                )
                row["proof"] = status["result"]
                assert row["proof"] == result
                assert status["current"] == (change in ("same", "failure"))
                if change in ("files", "HEAD"):
                    assert status["historical"] and status["check"]["passed"]
                with client(lab, cli, http.server_port) as term:
                    expect(term, "fixture")
                    term.send("/status\r")
                    expect(term, "Proof at open · " + result)
                    term.send("\x1b")
                    expect(term, "Crimson")
        assert not http.seen


def endings(cli):
    for ending in ("budget", "blocked"):
        for mode in ("json", "human", "tui"):
            replies = (
                [[call("read_range", path="missing.py")]] * 3
                if ending == "blocked"
                else []
            )
            with (
                check(f"T21 {ending}, {mode}") as row,
                Lab() as lab,
                endpoint([*replies, "I tested it, success."]) as http,
            ):
                flags = [
                    "--close-turns",
                    "--rounds",
                    "4" if ending == "blocked" else "0",
                ]
                if mode == "tui":
                    with client(lab, cli, http.server_port, *flags) as term:
                        expect(term, "fixture")
                        term.send("Go\r")
                        screen = expect(term, "Turn incomplete · " + ending, 2)
                        assert (
                            b"Turn finished" not in screen
                            and b"I tested it" not in screen
                        )
                else:
                    flags += ["--json"] if mode == "json" else []
                    answer = agent(lab, cli, http, "run", *flags, "Go")
                    row["exit"] = 0
                    assert "I tested it" not in answer
                    if mode == "json":
                        status = json.loads(answer)["data"]["status"]
                        assert (
                            status["ending"] == ending
                            and status["result"] == "unverified"
                        )
                    else:
                        assert "Turn incomplete · " + ending in answer
                    saved = json.loads(agent(lab, cli, http, "status", "--json"))[
                        "data"
                    ]
                    assert saved["ending"] == ending
                row["requests"] = len(http.seen)
                assert len(http.seen) == len(replies) + 1


def interrupted(cli):
    with (
        check("T21 interrupted stream after a passing check") as row,
        Lab() as lab,
        endpoint([Cut("interrupted", 9)]) as http,
    ):
        (lab.project / "test_a.py").write_text(
            "import unittest\nclass T(unittest.TestCase):\n def test_a(self): pass\n"
        )
        assert json.loads(
            agent(lab, cli, http, "check", "--check", "python", "--json")
        )["data"]["passed"]
        agent(lab, cli, http, "run", "Go", code=2)
        row["exit"] = 2
        status = json.loads(agent(lab, cli, http, "status", "--json"))["data"]
        row["ending"] = status.get("ending")
        assert (
            row["ending"] == "interrupted"
            and status["current"]
            and status["result"] == "check passed"
        )


def config(srv):
    for flags in [
        ["--ctx", "65536", "--ctx", "131072"],
        ["--margins", "0.5,x,1"],
        ["--margins", "0.5,1,2"],
        ["--margins", "NaN,1"],
        ["--call-margins", "0.5,1,no,2"],
        ["--margins", "0.5,1", "--no-margins"],
        ["--call-margins", "0.5,1,2", "--spec", "0"],
    ]:
        with check("T23 invalid " + " ".join(flags)) as row, Lab() as lab:
            lab.env["AMD_ENGINE_MODEL"] = str(MODEL)
            done, _ = lab.run([str(srv), "--print-config", *flags])
            row["exit"] = done.returncode
            assert done.returncode == 2 and flags[0] in done.stderr and not done.stdout
    for explicit in [False, True]:
        with (
            check(f"T23 default and environment sources, override={explicit}") as row,
            Lab() as lab,
        ):
            lab.env.update(
                AMD_ENGINE_MODEL=str(MODEL), PF_F16="split", PF_MAX_TOK="512"
            )
            extra = ["--prefill", "dense", "--ctx", "65536"] if explicit else []
            done, _ = lab.run([str(srv), "--print-config", *extra])
            assert done.returncode == 0, done.stderr[-300:]
            data = json.loads(done.stdout)
            row["values"] = [
                data[k] for k in ("ctx", "prefill_format", "prefill_chunk_tokens")
            ]
            assert row["values"] == [
                65536 if explicit else 131072,
                "dense" if explicit else "split",
                512,
            ]
            sources = data["sources"]
            row["sources"] = [
                sources[k] for k in ("ctx", "prefill_format", "prefill_chunk_tokens")
            ]
            assert row["sources"] == [
                "--ctx" if explicit else "default",
                "--prefill" if explicit else "PF_F16",
                "PF_MAX_TOK",
            ]


def preferences(cli):
    for raw in ['{"legacy":true}', '{"hide":["old_key"]}', '{"ascii":']:
        with check(f"T23 bad preferences {raw}") as row, Lab() as lab:
            from h00_run_idle import opened

            path = lab.home / ".amd-engine/tui.json"
            path.parent.mkdir()
            path.write_text(raw)
            term = opened(lab, cli, "--port", "9")
            try:
                expect(term, "tui.json", 1)
                row["exit"] = term.proc.wait(2)
                assert row["exit"] == 2 and path.read_text() == raw
            finally:
                term.close()
    with (
        check("T23 duplicate settings do not change a session"),
        Lab() as lab,
        endpoint() as http,
    ):
        lines = "/engine effort=low effort=high\n/engine\n"
        a, b = map(
            json.loads,
            agent(lab, cli, http, "chat", "--json", lines=lines).splitlines(),
        )
        assert (
            "duplicate" in a.get("error", "")
            and b["data"]["settings"]["effort"] == "auto"
        )
        assert not http.seen


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("cli", type=pathlib.Path)
    parser.add_argument("server", type=pathlib.Path)
    parser.add_argument("--out", type=pathlib.Path)
    parser.add_argument(
        "--portable",
        action="store_true",
        help="skip checks requiring Bubblewrap or model files",
    )
    args = parser.parse_args()
    cli = args.cli.resolve()
    for part in (terminal, health, endings, preferences):
        part(cli)
    settings(cli, agent, endpoint)
    if not args.portable:
        evidence(cli)
        interrupted(cli)
        stopped(cli, agent, endpoint)
        config(args.server.resolve())
    sys.exit(finish(args.out))


if __name__ == "__main__":
    main()
