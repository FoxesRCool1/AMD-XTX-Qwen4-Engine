"""Probe the restricted release in fresh homes. No inference or device access."""

import argparse
import hashlib
import json
import sqlite3
from contextlib import closing
from pathlib import Path

from h00_lab import Lab, manifest, net, starts
from h00_server import server
from h00_sessions import call

READ_ONLY = {
    "list_files",
    "search",
    "read_range",
    "git_diff",
    "document_read",
    "document_search",
}


def emit(case, **data):
    print(json.dumps({"case": case, **data}, sort_keys=True))


def sha(path):
    with path.open("rb") as binary:
        return hashlib.file_digest(binary, "sha256").hexdigest()


def client(lab, http, cli, command, *args, lines=()):
    done, events = lab.run(
        [str(cli), "agent", command, "--port", str(http.server_port), *args],
        input="".join(line + "\n" for line in lines),
        timeout=20,
    )
    assert done.returncode == 0, done.stderr[-500:]
    assert not net(events, "external", "name")
    assert len(starts(events)) == 1, starts(events)
    return [json.loads(line) for line in done.stdout.splitlines()]


def inspect(cli):
    with Lab() as lab, server([], []) as http:
        try:
            (row,) = client(lab, http, cli, "doctor", "--json")
            assert not http.seen and row["problem"] is None
            assert row["backend"] == "http" and row["controller"] == "disabled"
            for key in ("native_build", "blink_build", "h20_demo_build"):
                if row[key] is not False:
                    raise SystemExit(f"release refused, {key} enabled")
            engine = row["engine"]
            assert engine["render"] == "adapter"
            features = engine["capabilities"]["features"]
            assert features["tools"]["enabled"] and features["streaming"]["enabled"]
            off = [
                "edit",
                "run_check",
                "checkpoint",
                "restore",
                "draft_prefill",
                "fork",
                "batching",
            ]
            assert all(features[k]["enabled"] is False for k in off)
            emit(
                "doctor",
                sha256=sha(cli),
                disabled=off,
                controller=row["controller"],
                render=engine["render"],
                backend=row["backend"],
                model_calls=len(http.seen),
            )
        finally:
            http.shutdown()


def conversation(cli, mode):
    with Lab() as lab, server(["Hello."], []) as http:
        if mode is not None:
            lab.env.update(
                AMD_H20_LIVE=mode, AMD_H20_PIN_GUIDE="0", AMD_AGENT_PREPARE_PYTHON="0"
            )
        before = manifest(lab.project)
        try:
            commands = [
                "/append Do this.",
                "/steer Do that.",
                "/live-resume 1 1",
                "/h20-demo green",
                "/push origin main",
            ]
            rows = client(
                lab,
                http,
                cli,
                "chat",
                "--events",
                lines=[
                    "/permissions",
                    "/swarm",
                    "/pin Keep it brief.",
                    "Explain the project.",
                    *commands,
                ],
            )
            permissions, swarm, _, _ = [
                r["data"] for r in rows if r["event"] == "result"
            ]
            assert (
                permissions["isolated_edit"] is False and permissions["check"] is None
            )
            assert swarm["enabled"] is False
            errors = [r["error"] for r in rows if r["event"] == "error"]
            assert len(errors) == len(commands) and all(
                "Unknown command" in e for e in errors
            ), errors
            assert not any(r["event"] in ("live", "tool_start") for r in rows)
            (req,) = http.seen
            assert req["stream"] is True and req["seed"] == 11
            assert (
                not {
                    "native_checkpoint",
                    "h20_admit",
                    "h20_side",
                    "swarm_pair",
                    "amd_decision",
                }
                & req.keys()
            )
            assert "[User pins v1]" in str(req["messages"])
            names = [tool["function"]["name"] for tool in req["tools"]]
            assert sorted(names) == sorted(READ_ONLY), names
            assert manifest(lab.project) == before
            with closing(
                sqlite3.connect(next(lab.sessions.rglob("history.sqlite")))
            ) as db:
                assert db.execute("pragma user_version").fetchone() == (7,)
                assert db.execute(
                    "select count(*) from sqlite_master where name='live_plan'"
                ).fetchone() == (0,)
                assert db.execute(
                    "select count(*) from events where kind in ('tool_start','tool_route','reads_overlap','decision')"
                ).fetchone() == (0,)
            emit(
                "chat",
                live_env=mode,
                tools=names,
                format=7,
                edit=permissions["isolated_edit"],
                check=permissions["check"],
                swarm=swarm["enabled"],
                model_calls=len(http.seen),
                refused=commands,
                live_steps=0,
            )
        finally:
            http.shutdown()


def denied(cli, name):
    args = (
        {"path": "unexpected.txt", "old": "", "new": "unexpected", "version": "new"}
        if name == "apply_patch"
        else {}
    )
    with Lab() as lab, server([[call(name, **args)]], []) as http:
        try:
            before = manifest(lab.project)
            rows = client(
                lab, http, cli, "chat", "--events", lines=["Inspect this project."]
            )
            assert rows[-1]["event"] == "error" and len(http.seen) == 1, rows[-1]
            assert "unknown or forbidden tool" in rows[-1]["error"], rows[-1]
            assert not any(r["event"] == "tool_start" for r in rows)
            assert manifest(lab.project) == before
            emit("denied", tool=name, tool_starts=0)
        finally:
            http.shutdown()


def worker(srv, model):
    with Lab() as lab:

        def config(*args, **env):
            result, events = lab.run(
                [str(srv), "--print-config", "--model", str(model), *args],
                env=lab.env | env,
            )
            assert result.returncode == 0, result.stderr[-500:]
            assert not net(events, "external", "name", "loopback")
            return json.loads(result.stdout)

        row = config()
        assert row["listener"] == {"numeric_loopback": True, "port": 8090}
        assert row["build_features"] == {
            "decision": False,
            "blink": False,
            "transfer_profile": False,
        }
        assert row["seqs"] == 1 and row["kv"] == "q8_0" and row["ctx"] == 131072
        assert all(
            row[k] is False for k in ("diagnostics", "h20_side", "isolated_swarm")
        )
        assert all(
            row.get(k) is None
            for k in ("swarm", "decision_mode", "round_log", "test_token_log", "mmproj")
        )
        assert all(
            row["sources"][k] == "default"
            for k in ("h20_side", "seqs", "swarm", "decision_mode")
        )
        emit(
            "server",
            sha256=sha(srv),
            **{
                k: row[k]
                for k in (
                    "listener",
                    "build_features",
                    "h20_side",
                    "seqs",
                    "kv",
                    "ctx",
                    "isolated_swarm",
                    "mtp_active",
                    "spec_depth",
                    "profile",
                )
            },
        )
        for switch, seats, expected in [
            ("0", 1, False),
            ("yes", 1, False),
            ("1", 1, True),
            ("1", 2, False),
        ]:
            row = config("--seqs", str(seats), AMD_H20_SIDE=switch)
            assert row["sources"]["h20_side"] == "AMD_H20_SIDE"
            assert row["h20_side"] is expected
            emit("side", side_env=switch, seqs=seats, enabled=row["h20_side"])


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("release checks require Python assertions")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("--server", type=Path)
    parser.add_argument("--model", type=Path)
    args = parser.parse_args()
    if bool(args.server) != bool(args.model):
        parser.error("provide both --server and --model")
    binary = args.cli.resolve()
    inspect(binary)
    for mode in (None, "0", "on"):
        conversation(binary, mode)
    for tool in ("run_check", "apply_patch", "mcp__probe__look", "git_push"):
        denied(binary, tool)
    if args.server:
        worker(args.server.resolve(), args.model.resolve())
