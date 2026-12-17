"""T15/T24. Observe STOP, correction and crash recovery at explicit live barriers."""

import argparse
import contextlib
import json
import os
import pathlib
import queue
import select
import signal
import sqlite3
import subprocess
import threading
import time
from http.server import ThreadingHTTPServer

from h00_checks import check, finish
from h00_effects_trust import ASK_TOOL, EXTENSION
from h00_lab import Lab
from h00_server import Hold, server
from h00_sessions import call
from h20_gate import GATE, stopped_check
from h20_order import FinalToken


class Client:
    def __init__(
        self, cli, lab, http, *, trust=False, options=(), mode="rules", check=True
    ):
        self.events = queue.Queue()
        self.proc = subprocess.Popen(
            [
                cli,
                "agent",
                "chat",
                "--events",
                *(["--trust-project"] if trust else []),
                "--workspace",
                lab.project,
                *(["--check", "python"] if check else []),
                "--port",
                str(http.server_port),
                "--seconds",
                "30",
                *options,
            ],
            env=lab.env | {"AMD_H20_LIVE": mode},
            cwd=lab.project,
            stdin=-1,
            stdout=-1,
            stderr=subprocess.DEVNULL,
            text=True,
        )
        self.reader = threading.Thread(target=self.lines, daemon=True)
        self.reader.start()

    def lines(self):
        for line in self.proc.stdout:
            self.events.put(json.loads(line))
        self.events.put({"event": "closed"})

    def send(self, line):
        print(line, file=self.proc.stdin, flush=True)

    def receive(self, *wanted):
        end = time.monotonic() + 10
        while True:
            try:
                event = self.events.get(timeout=max(0, end - time.monotonic()))
            except queue.Empty:
                raise AssertionError(f"missing {wanted}") from None
            kind = event["event"]
            if kind == "live":
                kind = event["data"]["state"]
            if kind in wanted:
                return event
            assert kind not in ("result", "closed", "error", "refused"), event

    def close(self):
        self.proc.stdin.close()
        try:
            self.proc.wait(timeout=3)
        except subprocess.TimeoutExpired:
            self.proc.kill()
            self.proc.wait()
        self.reader.join(2)
        self.proc.stdout.close()


def plan(db):
    return json.loads(
        db.execute(
            "select body from live_plan where job=1 order by revision desc limit 1"
        ).fetchone()[0]
    )


@contextlib.contextmanager
def scene(cli, first, *, mcp=False, options=()):
    with Lab() as lab:
        (lab.project / "test_gate.py").write_text(GATE)
        http = server([first, "Finished."], [])
        if mcp:
            if os.getenv("CLI_HTTP_ONLY"):
                spec = {"url": f"http://127.0.0.1:{http.server_port}/mcp"}
            else:
                spec = EXTENSION | {"args": [*EXTENSION["args"], "pause-after-call"]}
            (lab.project / ".mcp.json").write_text(
                json.dumps({"mcpServers": {"probe": spec}})
            )
        client = Client(cli, lab, http, trust=mcp, options=options)
        try:
            if mcp:
                client.send("/mcp")
                identity = client.receive("result")["data"]["servers"][0]["id"]
                for cmd in (
                    f"start probe {identity}",
                    "load probe look",
                    "allow probe look {}",
                ):
                    client.send("/mcp " + cmd)
                    client.receive("result")
            client.send("Check the project.")
            client.receive("request")
            if isinstance(first, Hold):
                assert first.entered.wait(5)
            with contextlib.closing(
                sqlite3.connect(next(lab.sessions.rglob("history.sqlite")))
            ) as db:
                yield lab, http, client, db
        finally:
            if isinstance(first, Hold):
                first.release.set()
            client.close()
            http.shutdown()
            http.server_close()


def stop(cli, fault):
    first = Hold([call("list_files")])
    with (
        check(f"T15 E08 STOP before first token, {fault}") as row,
        scene(cli, first) as (lab, http, c, db),
    ):
        c.send("/queue Never dispatch this.")
        assert c.receive("pending")["data"]["id"] == 1
        assert plan(db)["steps"][1]["phase"] == "pending"
        if fault != "normal":
            when = "json_extract(new.body,'$.stopped')=1"
            if fault != "persistent":
                when += " and json_extract(new.body,'$.steps[0].phase')='started'"
            db.execute(f"""create trigger reject_stop before insert on live_plan
                          when {when}
                          begin select raise(abort,'stop write failed'); end""")
        if fault == "both":
            # A self-link cannot be opened for writing and exists() returns false.
            next(lab.sessions.rglob("history.sqlite")).with_name("cancel").symlink_to(
                "cancel"
            )
        c.send("/stop")
        receipt = c.receive("stopped", "refused")["data"]
        row["notice"] = receipt["text"]
        if fault != "normal":
            assert "stop write failed" in row["notice"]
        if fault == "both":
            assert "Could not write cancel file" in row["notice"]
            assert first.closed.wait(5), "the blocked request was not cancelled"
        first.release.set()
        end = c.receive("error", "result")
        row["requests"] = len(http.seen)
        row["tools"] = db.execute(
            "select count(*) from events where kind='tool_start'"
        ).fetchone()[0]
        row["phases"] = [s["phase"] for s in plan(db)["steps"]]
        assert (
            receipt["state"] == "stopped" and row["requests"] == 1 and not row["tools"]
        ), row
        if fault == "persistent":
            assert end["event"] == "error" and "stop write failed" in end["error"]
            assert row["phases"] == ["started", "pending"] and not plan(db)["stopped"]
            c.close()
            with contextlib.closing(Client(cli, lab, http)) as restart:
                restart.send("/live-resume 1 1")
                assert "expected a stopped job" in restart.receive("error")["error"]
            assert len(http.seen) == 1
            row["resume_refused"] = True
            return
        assert end["event"] == "error" and end["error"] in (
            "cancelled",
            "job stopped",
        ), end
        assert row["phases"] == ["cancelled", "pending"] and plan(db)["stopped"]


def crash(cli, tool=None):
    mcp = tool == "mcp"
    first = ASK_TOOL if mcp else [call("run_check")] if tool else Hold()
    label = f"E11 after {tool} start" if tool else "E10 after receipt"
    with (
        check(f"T24 SIGKILL {label}") as row,
        scene(cli, first, mcp=mcp) as (lab, http, c, db),
    ):
        if tool:
            child = stopped_check(
                c.proc.pid, b"pause-after-call" if mcp else b"unittest"
            )
        for i in (1, 2):
            c.send("/append Do this once.")
            assert c.receive("pending")["data"]["id"] == i
        saved = plan(db)
        assert [s["phase"] for s in saved["steps"]] == ["started", "pending"]
        assert saved["seen"] == [0, 1, 2]
        with contextlib.ExitStack() as cleanup:
            if tool:
                fd = os.pidfd_open(child)
                cleanup.callback(os.close, fd)
            c.proc.kill()
            assert c.proc.wait(timeout=5) == -signal.SIGKILL
            if tool:
                # The sandbox can outlive its parent briefly. pidfd also handles zombies.
                assert select.select([fd], [], [], 5)[0], "orphaned check"
        if not tool:
            assert first.closed.wait(5)
        with contextlib.closing(Client(cli, lab, http, trust=mcp)) as restart:
            if mcp:
                restart.send("/mcp")
                info = restart.receive("result")["data"]
                assert not info["servers"][0]["connected"] and not info["loaded"]
                row["reconnected"] = False
            restart.send("/live-plan 1")
            assert restart.receive("result")["data"]["plan"] == saved
            restart.send("/live-resume 1 1")
            error = restart.receive("error")["error"]
            assert (
                "unresolved tool effect" if tool else "expected a stopped job"
            ) in error, error
            if tool:
                restart.send("Check the project.")
                assert "unresolved effect" in restart.receive("error")["error"]
        row["requests"] = len(http.seen)
        row["tool_starts"] = db.execute(
            "select count(*) from events where kind='tool_start'"
        ).fetchone()[0]
        assert row["requests"] == 1 and row["tool_starts"] == int(bool(tool))
        assert plan(db) == saved
        row["received"] = saved["seen"][1:]
        row["pending"] = len(saved["steps"]) - 1


def running(cli, action):
    with (
        check(f"T24 E07/E08 {action} during check") as row,
        scene(cli, [call("run_check")]) as (_, http, c, db),
    ):
        child = stopped_check(c.proc.pid)
        c.send("/status")
        assert "pending" in c.receive("status")["data"]["text"]
        if action == "stop":
            c.send("/queue Never dispatch this.")
            c.receive("pending")
            c.send("/stop")
            c.receive("stopped")
            assert "cancelled" in c.receive("error")["error"]
            assert plan(db)["stopped"] and len(http.seen) == 1
            assert [s["phase"] for s in plan(db)["steps"]] == ["cancelled", "pending"]
        else:
            c.send("/steer Report the check once.")
            c.receive("pending")
            assert stopped_check(c.proc.pid) == child
            os.kill(child, signal.SIGCONT)
            c.receive("applied")
            c.receive("result")
            assert len(http.seen) == 2 and "Report the check once." in str(
                http.seen[1]["messages"]
            )
        row["events"] = [
            k
            for (k,) in db.execute(
                "select kind from events where kind in ('tool_start','tool_end','steer','interrupted') order by seq"
            )
        ]
        assert row["events"] == (
            ["tool_start", "interrupted"]
            if action == "stop"
            else ["tool_start", "tool_end", "steer"]
        ), row
        row["requests"] = len(http.seen)


def overload(cli):
    """E21. The first side answer is paused while 99 more questions arrive."""
    with (
        check("T24 E21 side backlog with 100 receipts") as row,
        Lab() as lab,
        ThreadingHTTPServer(("127.0.0.1", 0), FinalToken) as srv,
    ):
        srv.main_done, srv.side = threading.Event(), threading.Event()
        srv.main, srv.sides, srv.delay = [], [], False
        threading.Thread(target=srv.serve_forever, daemon=True).start()
        try:
            with contextlib.closing(Client(cli, lab, srv)) as c:
                c.send("Hold the main answer.")
                assert c.receive("text")["data"] == "LAST"
                c.send("/btw Question 1?")
                assert c.receive("side")["data"]["id"] == 1
                assert c.receive("side_text")["data"] == "QUARTZ"
                for i in range(2, 101):
                    c.send(f"/btw Question {i}?")
                for i in range(2, 101):
                    notice = c.receive("side", "refused")["data"]
                    assert notice["id"] == i and notice["job"] == 1
                    if i <= 9:
                        assert notice["state"] == "side"
                    else:
                        assert (
                            notice["state"] == "refused"
                            and "queue unavailable" in notice["text"]
                        )
                assert len(srv.sides) == 1
                srv.side.set()
                ids = [c.receive("side_done")["data"]["id"] for _ in range(9)]
                assert ids == list(range(1, 10)) and len(srv.sides) == 9
                for i, body in enumerate(srv.sides, 1):
                    assert body["messages"][-1]["content"].endswith(f"Question {i}?")
                srv.main_done.set()
                c.receive("result")
                assert len(srv.main) == 1
                row.update(
                    completed=ids, refused=100 - len(ids), main_calls=len(srv.main)
                )
        finally:
            srv.side.set()
            srv.main_done.set()
            srv.shutdown()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=pathlib.Path)
    parser.add_argument("--out", type=pathlib.Path)
    args = parser.parse_args()
    binary = args.cli.resolve()
    stop(binary, "normal")
    stop(binary, "journal")
    stop(binary, "both")
    stop(binary, "persistent")
    crash(binary)
    overload(binary)
    if not os.getenv("CLI_HTTP_ONLY"):
        crash(binary, "check")
        crash(binary, "mcp")
        running(binary, "stop")
        running(binary, "steer")
    raise SystemExit(finish(args.out))
