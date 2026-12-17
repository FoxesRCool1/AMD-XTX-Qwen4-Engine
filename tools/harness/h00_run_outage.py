"""T16 and T17 of todo/2026-12-16-h00.md: the server is missing, late, hanging, cut off or refuses."""

import json
import subprocess
import time

import h00_server
from h00_checks import check
from h00_lab import Lab, descendants
from h00_run_idle import drain, plain
from h00_server import Cut, Hold, server
from h00_sessions import call

REFUSALS = {
    "a full queue": (h00_server.QUEUE_FULL, "request queue full"),
    "a sleeping engine": (h00_server.ASLEEP, "POST /resume"),
    "a stopped engine": (h00_server.STOPPED, "the engine has stopped"),
    "a card without room": (h00_server.NOT_LOADED, "only 3.000 GiB free"),
}
# The only requests a client may send without being asked to.
QUIET = {
    "/health",
    "/v1/models",
    "/apply-template",
    "/tokenize",
    "/v1/chat/completions",
}


def turn(lab, cli, http, *options):
    command = [cli, "agent", "run", "--json", "--port", http.server_port]
    command += ["--workspace", lab.project, *options, "Go"]
    return subprocess.run(
        [str(c) for c in command],
        env=lab.env,
        cwd=lab.project,
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )


def key(term, text):
    """Milliseconds until a typed text is on the screen."""
    asked = time.monotonic()
    term.send(text)
    term.until(text, 10)
    return round((time.monotonic() - asked) * 1000)


def missing(cli):
    with check("T16 no server: one message, keys stay usable") as row, Lab() as lab:
        http = server(["Hello."], [], listen=False)
        with plain(lab, cli, "--port", str(http.server_port), w=140) as term:
            term.until("Cannot connect to 127.0.0.1")
            row["key ms"] = key(term, "abc")
            drain(term, 12)
            assert term.data.count(b"Cannot connect") <= 1, "the message repeats"
            asked = time.monotonic()
            http.listen()
            # A key is enough to look again, however long the pause has become.
            term.send("d")
            term.until("fixture", 5)
            row["found after s"] = round(time.monotonic() - asked, 1)
            assert row["found after s"] <= 3 and row["key ms"] < 500
            term.send("\x15Hi\r")
            term.until("Hello.")
            term.until("Turn finished")
        http.shutdown()
    with check("T16 no server: a single run ends at once") as row, Lab() as lab:
        http = server([], [], listen=False)
        started = time.monotonic()
        done = turn(lab, cli, http)
        row["seconds used"] = round(time.monotonic() - started, 2)
        assert done.returncode == 2 and "Cannot connect" in done.stderr, done.stderr
        assert row["seconds used"] < 2
        http.server_close()


def hanging(cli):
    with check("T16 the server accepts and never answers") as row, Lab() as lab:
        http = server(["Hello."], [])
        http.always = Hold()
        with plain(lab, cli, "--port", str(http.server_port), w=140) as term:
            row["key ms"] = key(term, "abc")
            term.send("\x15Hi\r")
            drain(term, 1)
            row["key ms in the turn"] = key(term, "xyz")
            asked = time.monotonic()
            term.send(b"\x1b")
            term.until("cancelled")
            row["stopped after ms"] = round((time.monotonic() - asked) * 1000)
            assert max(v for k, v in row.items() if "ms" in k) < 500, row
            assert not http.seen
            http.always = None
            term.send("\x15Again\r")
            term.until("Hello.")
            term.until("Turn finished")
        http.shutdown()
    with check("T16 a limit of 2 s holds while the server hangs") as row, Lab() as lab:
        http = server([Hold()], [])
        started = time.monotonic()
        done = turn(lab, cli, http, "--seconds", "2")
        row["seconds used"] = round(time.monotonic() - started, 2)
        assert done.returncode == 2 and "deadline" in done.stderr, done.stderr
        assert row["seconds used"] < 3 and len(http.seen) == 1
        http.shutdown()


def cut(cli):
    """A stream that breaks off must not run half a call, ask again or leave the session unusable."""
    edit = [call("apply_patch", path="n.py", version="new", old="", new="x = 1\n")]
    for reset in (False, True):
        how = "reset" if reset else "closed"
        with check(f"T16 a call whose stream is {how} never runs") as row, Lab() as lab:
            (lab.project / "app.py").write_text("a = 1\n")
            body = h00_server.frames([{"id": "x", **edit[0]}], "tool_calls", {})
            row["cut after"] = points = [0, 1, 60, 200, 400, len(body) // 2]
            for after in points:
                http = server([Cut(edit, after, reset), "Later."], [])
                name = f"cut-{after}"
                options = ["--mode", "isolated-edit", "--session", name]
                done = turn(lab, cli, http, *options)
                assert done.returncode == 2, (after, done.returncode, done.stderr)
                assert len(http.seen) == 1, f"asked {len(http.seen)} times"
                done = turn(lab, cli, http, *options)
                assert done.returncode == 0, (after, done.stderr)
                told = json.loads(done.stdout)["data"]
                assert not told["status"]["changed"], "half a call was carried out"
                assert told["status"]["counters"]["tools"] == 0
                http.shutdown()
    with (
        check("T16 the connection breaks after a tool has run: it runs once") as row,
        Lab() as lab,
    ):
        (lab.project / "app.py").write_text("a = 1\n")
        http = server([edit, Cut("Done.", 30, True), "Still done."], [])
        options = ["--mode", "isolated-edit"]
        assert turn(lab, cli, http, *options).returncode == 2
        done = turn(lab, cli, http, *options)
        assert done.returncode == 0, done.stderr
        told = json.loads(done.stdout)["data"]
        row["tools"] = told["status"]["counters"]["tools"]
        assert row["tools"] == 1 and told["diff"].count("+x = 1") == 1, told["diff"]
        # The next request tells the model what has already happened.
        assert "n.py" in json.dumps(http.seen[-1]["messages"])
        assert len(http.seen) == 3
        http.shutdown()


def refusals(cli):
    for name, (fault, text) in REFUSALS.items():
        with check(f"T17 {name}: told once, not repeated") as row, Lab() as lab:
            http = server([fault, "Hello again."], [])
            with plain(lab, cli, "--port", str(http.server_port), w=200) as term:
                term.until("fixture")
                term.send("Hi\r")
                term.until(text)
                drain(term, 2)
                assert len(http.seen) == 1, f"asked {len(http.seen)} times"
                term.send("Again\r")
                term.until("Hello again.")
                # Ctrl+D is ignored during streaming. Wait for the committed turn.
                term.until("Turn finished")
                assert len(http.seen) == 2
            paths = {path for _, _, path in http.log}
            row["paths"] = sorted(paths)
            # Never unloads, wakes or puts to sleep a server it does not own.
            assert paths <= QUIET, paths
            assert [method for _, method, path in http.log if path == "/health"] == [
                "GET"
            ]
            http.seen.clear()
            http.replies[:] = [fault]
            done = turn(lab, cli, http, "--session", "other")
            assert done.returncode == 2 and text in done.stderr, done.stderr
            assert len(http.seen) == 1
            http.shutdown()
            assert not descendants()


def run(cli):
    missing(cli)
    hanging(cli)
    cut(cli)
    refusals(cli)
