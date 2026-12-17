"""Part of h00_control.py: the observers follow the real `crimson` of a build state."""

import contextlib
import json
import os
import pathlib
import signal
import socket
import subprocess
import time
import urllib.request

import h00_card
import h00_golden
from h00_checks import Open, check
from h00_lab import (
    Lab,
    changes,
    descendants,
    devices,
    difference,
    manifest,
    net,
    read,
    starts,
)
from h00_server import server
from h00_sessions import APP, SESSIONS, TEST, call, patch

MODEL = pathlib.Path.home() / "Downloads/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf"


def quiet(lab, events, port):
    """What holds for every use of the client without the Internet."""
    assert not lab.outside(events), lab.outside(events)
    assert not net(events, "external", "name"), net(events, "external", "name")
    assert {e["to"] for e in net(events, "loopback")} == {f"127.0.0.1:{port}"}


def sandbox(cli):
    with (
        check("client: an edit and a sandboxed test, files and calls agree") as row,
        Lab() as lab,
    ):
        probe = [
            "/usr/bin/bwrap",
            "--unshare-all",
            "--unshare-user",
            "--disable-userns",
        ]
        probe += ["--ro-bind", "/", "/", "/usr/bin/true"]
        if subprocess.run(probe, capture_output=True, check=False).returncode:
            raise Open("bubblewrap cannot create a user namespace")
        (lab.project / "app.py").write_text(APP)
        (lab.project / "test_app.py").write_text(TEST)
        replies = [
            [call("read_range", path="app.py")],
            patch,
            [call("run_check")],
            "Fixed.",
        ]
        http = server(replies, [])
        before = manifest(lab.root)
        options = ["--mode", "isolated-edit", "--check", "python", "--events"]
        command = [cli, "agent", "chat", "--workspace", lab.project, "--session", "lab"]
        command += [*options, "--port", http.server_port]
        done, events = lab.run(
            [str(c) for c in command], "Fix add() and run the check.\n"
        )
        http.shutdown()
        assert done.returncode == 0, done.stderr
        told = [json.loads(line) for line in done.stdout.splitlines()]
        tools = [e["data"]["name"] for e in told if e["event"] == "tool_start"]
        assert tools == ["read_range", "apply_patch", "run_check"], tools
        quiet(lab, events, http.server_port)
        row["programs"] = [pathlib.Path(e["paths"][0]).name for e in starts(events)]
        inside = [e for e in starts(events) if e.get("sandbox")]
        assert any("unittest" in e["argv"] for e in inside), row["programs"]
        found = difference(before, manifest(lab.root))
        found = {p for p in found if not p.startswith(("watch", "observed"))}
        written = {
            p for e in changes(events) for p in [*e["paths"], *e.get("real", ())]
        }
        unseen = {p for p in found if str(lab.root / p) not in written}
        row["changed files"] = len(found)
        assert found and not unseen, unseen
        assert not any(p.startswith("project") for p in found), found
        assert not descendants()


def terminal(cli):
    with check("client: terminal in a Git project with open work") as row, Lab() as lab:
        lab.repository()
        http = server(["Hello from the fixture."], [])
        before = lab.git_state(), manifest(lab.project)
        with lab.terminal(cli, "--port", str(http.server_port), w=120) as term:
            term.until("fixture")
            term.send("Hi\r")
            term.until("Hello from the fixture.")
            term.until("Turn finished")
        events = read(lab.log(term.proc))
        http.shutdown()
        quiet(lab, events, http.server_port)
        assert len(http.seen) == 1
        assert (lab.git_state(), manifest(lab.project)) == before
        row["programs"] = [" ".join(e["argv"])[:120] for e in starts(events)]
        assert next(e for e in events if e.get("main"))["left"] == []
        assert not descendants()


def barrier(cli):
    with (
        check("client: a crash at the first sync of the session database") as row,
        Lab() as lab,
    ):
        http = server(["Hello."], [])
        command = [
            str(cli),
            "agent",
            "run",
            "--workspace",
            str(lab.project),
            "--session",
            "lab",
        ]
        command += ["--port", str(http.server_port), "Hi"]
        syncs = {"calls": ["fsync", "fdatasync"], "path": "*/history.sqlite*"}
        done, events = lab.run(command, rules=[syncs | {"name": "sync", "do": "kill"}])
        http.shutdown()
        assert done.returncode == -signal.SIGKILL, (done.returncode, done.stderr)
        row["at"] = next(e["call"] for e in events if e["kind"] == "rule")


def unchanged(cli):
    """The observer must not change what it looks at."""
    with (
        check("client: frozen sessions are equal with and without the observer") as row,
        Lab() as lab,
    ):
        observed = str(lab.observed(cli))
        row["sessions"], seconds = len(SESSIONS), [0, 0]
        for name in SESSIONS:
            results = []
            for i, program in enumerate((str(cli), observed)):
                start = time.monotonic()
                results.append(h00_golden.session(program, name, None))
                seconds[i] += time.monotonic() - start
            assert not (found := h00_golden.first_difference(*results)), (name, found)
        logs = [read(p) for p in lab.logs.glob("*.log")]
        assert len(logs) == len(SESSIONS)
        row["plain and observed seconds"] = [round(s, 2) for s in seconds]
        row["events"] = sum(len(log) for log in logs)


def client(cli):
    for part in (sandbox, terminal, barrier, unchanged):
        part(cli)


def card(cli, binary):
    """The real server with its model. Step 05 depends on seeing all of it."""
    model = pathlib.Path(os.environ.get("AMD_ENGINE_MODEL") or MODEL)
    with check("server: model load and one answer on the card") as row, Lab() as lab:
        if not model.exists():
            raise Open(f"no model at {model}")
        if h00_card.card("mem_info_vram_used") > 3 << 30:
            raise Open("the card is in use")
        began = time.time()
        before = manifest(model.parent, 0)
        lab.env["AMD_ENGINE_MODEL"] = str(model)
        with socket.socket() as free:
            free.bind(("127.0.0.1", 0))
            port = free.getsockname()[1]
        with (lab.root / "server.log").open("w") as out:
            command = [str(binary), "--offline", "--port", str(port)]
            proc = lab.start(command, stdout=out, stderr=out)
        wait_for(proc, port)
        command = [
            str(cli),
            "agent",
            "run",
            "--workspace",
            str(lab.project),
            "--session",
        ]
        command += ["lab", "--port", str(port), "Reply with the single word ready."]
        done, events = lab.run(command, timeout=120)
        assert done.returncode == 0 and "ready" in done.stdout.lower(), (
            done.stdout,
            done.stderr,
        )
        quiet(lab, events, port)
        with urllib.request.urlopen(
            f"http://127.0.0.1:{port}/health", timeout=5
        ) as reply:
            assert json.load(reply)["loaded"]
        proc.terminate()
        row["exit"] = proc.wait(60)
        events = read(lab.log(proc), 30)
        weights = [
            e for e in events if any(p.endswith(".gguf") for p in e.get("paths", ()))
        ]
        assert weights and all(e["access"] == "read" for e in weights), weights
        row["weights"] = sorted({pathlib.Path(e["paths"][0]).name for e in weights})
        row["devices"], row["events"] = devices(events), len(events)
        assert any(d.startswith("/dev/dri/") for d in row["devices"]), row["devices"]
        assert not lab.outside(events), lab.outside(events)
        assert not net(events, "external", "name", "loopback")
        folders = {
            p.removeprefix(str(lab.root)) for e in changes(events) for p in e["paths"]
        }
        row["changed folders"] = sorted({"/".join(p.split("/")[:4]) for p in folders})
        assert not difference(before, manifest(model.parent, 0), ignore=())
        assert not (found := h00_card.kernel(began)), found


def wait_for(proc, port):
    until = time.monotonic() + 30
    while True:
        with contextlib.suppress(OSError):
            return urllib.request.urlopen(
                f"http://127.0.0.1:{port}/health", timeout=1
            ).close()
        assert proc.poll() is None and time.monotonic() < until, proc.poll()
        time.sleep(0.1)
