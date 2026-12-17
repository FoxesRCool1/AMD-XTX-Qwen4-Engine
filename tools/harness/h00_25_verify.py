"""MA10. Independent loopback, child-process and SQLite oracles."""

import contextlib
import json
import os
import signal
import sqlite3
import subprocess
import sys
import time
from pathlib import Path

from h00_19_verify import result, sha
from h00_lab import Lab, net
from h00_live_safety import plan, scene, stopped_check
from h00_server import Handler, Hold, Server
from h00_sessions import call


class Target(Handler):
    def route(self, request):
        http = self.server
        http.received.append((self.path, request))
        if self.path == "/v1/models":
            meta = {
                "chat_protocol": "amd-engine-chat-v1",
                "engine": {"seq_ctx": http.window, "seqs": 1},
            }
            if http.identity == "short":
                meta["capabilities"] = {"schema": 1, "parallel_calls": False}
            elif http.identity == "text":
                meta = {"chat_protocol": "messages-v1", "n_ctx": http.window}
            model = {"id": http.identity, "meta": meta}
            return self.send(json.dumps({"data": [model]}).encode())
        if self.path == "/tokenize" and http.identity == "short":
            return self.send(
                json.dumps({"tokens": list(request["content"].encode()[::2])}).encode()
            )
        super().route(request)


@contextlib.contextmanager
def worker(*replies):
    def render(request):
        return "\n".join(
            (m["content"] or "")
            + "".join(c["function"]["name"] for c in m.get("tool_calls", []))
            for m in request["messages"]
        )

    http = Server(list(replies), [], 0, render)
    http.RequestHandlerClass = Target
    http.received = []
    http.window = 32768
    http.identity = "target"
    http.listen()
    try:
        yield http
    finally:
        http.shutdown()
        http.server_close()


def rows(db):
    return [
        (kind, json.loads(data))
        for kind, data in db.execute("select kind,data from events order by seq")
    ]


def invoke(lab, *args, error=None):
    cmd = [CLI, "agent", *args, "--json"]
    p = subprocess.run(
        cmd,
        cwd=lab.project,
        env=lab.env,
        text=True,
        capture_output=True,
        check=False,
        timeout=20,
    )
    if error:
        assert p.returncode and error in p.stderr, (args, p.stderr, p.stdout)
        return
    assert not p.returncode, (args, p.stderr, p.stdout)
    return json.loads(p.stdout)["data"]


def switch(http):
    return f"/model-switch {http.server_port} --apply"


def proof(case, start, test, reason, data, **extra):
    result(
        start,
        case,
        "loopback",
        BUILD,
        reason,
        json.dumps(data, sort_keys=True).encode(),
        test=test,
        **extra,
    )


def streams():
    for tool in (True, False):
        start = time.monotonic()
        first = Hold(
            [call("list_files", path="unfinished")] if tool else "A " * 100, after=169
        )
        delay = Hold("OK")
        with scene(CLI, first) as (lab, http, c, db), worker(delay, "B", "C") as b:
            c.send(switch(b))
            c.receive("switch_pending")
            assert delay.entered.wait(5)
            c.send("/steer Only use the latest correction.")
            c.receive("pending")
            c.send("/pin Marker 25.")
            c.receive("pending")
            c.send("/append Next action.")
            c.receive("pending")
            delay.release.set()
            c.receive("switched")
            first.release.set()
            seen = []
            while True:
                ev = c.receive("text", "result")
                if ev["event"] == "result":
                    assert ev["data"]["live"]["outcome"] == "completed"
                    break
                seen.append(ev["data"])
            assert seen == ["B", "C"], seen
            assert len(http.seen) == 1 and len(b.seen) == 3
            assert "tools" not in b.seen[0]
            text = b.render(b.seen[1])
            assert "latest correction" in text and "Marker 25" in text
            assert "Next action" not in text and "Next action" in b.render(b.seen[2])
            assert "A A A" not in text
            events = [k for k, _ in rows(db)]
            assert events.count("model_switch") == 1 and "tool_start" not in events
            assert len([k for k in events if k == "abandoned"]) == 1
            assert invoke(lab, "migrate", "--dry-run")["open_effects"] == 0
            proof(
                "M35" if tool else "M36",
                start,
                "streams",
                "discard old stream, preserve STEER, PIN and APPEND",
                events,
            )


def receipt():
    start = time.monotonic()
    with (
        scene(CLI, [call("run_check")]) as (lab, http, c, db),
        worker("OK", "Done") as b,
    ):
        child = stopped_check(c.proc.pid)
        c.send(switch(b))
        c.receive("switch_pending")
        os.kill(child, signal.SIGCONT)
        c.receive("switched")
        c.receive("result")
        events = rows(db)
        filtered = [
            (k, d) for k, d in events if k in ("tool_start", "model_switch", "tool_end")
        ]
        assert [k for k, d in filtered] == ["tool_start", "model_switch", "tool_end"], (
            filtered
        )
        (_, a), (_, barrier), (_, end) = filtered
        assert a["call_id"] == barrier["pending"] == end["call_id"]
        assert a["job"] == end["job"] == barrier["job"] == 1
        assert end["output"]["passed"] and len(http.seen) == 1
        assert len(b.seen) == 2 and b.seen[1]["messages"][-1]["role"] == "tool"
        assert invoke(lab, "migrate", "--dry-run")["open_effects"] == 0
        proof(
            "M37",
            start,
            "receipt",
            "one real check result, original job and execution ID across epoch",
            [k for k, d in filtered],
        )


def stop():
    start = time.monotonic()
    probe = Hold("OK")
    with scene(CLI, Hold()) as (lab, http, c, db), worker(probe) as b:
        c.send(switch(b))
        c.receive("switch_pending")
        assert probe.entered.wait(5)
        c.send(switch(b))
        assert "already pending" in c.receive("refused")["data"]["text"]
        invoke(lab, "model-switch", str(b.server_port), "--apply", error="session busy")
        assert not any(path in ("/sleep", "/unload") for _, _, path in http.log)
        proof(
            "M39",
            start,
            "stop",
            "second writer and duplicate live switch refused, no shared unload",
            len(b.seen),
        )
        c.send("/append Keep me.")
        c.receive("pending")
        c.send("/stop")
        c.receive("stopped")
        event = c.receive("error", "refused")
        if event["event"] == "live":
            c.receive("error")
        assert probe.closed.wait(2)
        probe.release.set()
        saved = plan(db)
        assert saved["stopped"] and saved["steps"][1]["instruction"] == "Keep me."
        assert len(b.seen) == len(http.seen) == 1
        assert all(k != "model_switch" for k, d in rows(db))
        assert (next(lab.sessions.rglob("history.sqlite")).parent / "cancel").exists()
        proof(
            "M38",
            start,
            "stop",
            "STOP retained and APPEND journaled without dispatch",
            saved,
        )


def selection():
    start = time.monotonic()
    with Lab() as lab, worker("OK", "B", "after restore") as b, worker("OK") as bad:
        invoke(lab, "pin", "private marker")
        port = str(b.server_port)
        args = ["model-switch", port]
        before = next(lab.sessions.rglob("history.sqlite"))
        with contextlib.closing(sqlite3.connect(before)) as db:
            prior = rows(db)
            assert not invoke(lab, *args, "--dry-run")["applied"]
            assert rows(db) == prior
            assert {p for p, _ in b.received} == {"/v1/models", "/health"}
            badarg = ["model-switch", str(bad.server_port), "--apply"]
            bad.render = lambda _: "dropped"
            invoke(lab, *badarg, error="dropped")
            assert rows(db) == prior
            ok = invoke(lab, *args, "--apply")
            assert ok["applied"] and ok["epoch"] == len(rows(db))
            assert "private marker" in str(b.received)
            assert invoke(lab, "run", "ask")["answer"] == "B"
            invoke(lab, "restore", "2")
            assert invoke(lab, "run", "again")["answer"] == "after restore"
            invoke(
                lab,
                "run",
                "--port",
                str(bad.server_port),
                "wrong",
                error="session bound",
            )
            b.identity = "changed"
            invoke(lab, "run", "identity", error="saved model identity changed")
            assert len(b.seen) == 3
            for addr in ["https://example.invalid", "127.0.0.1:8080", "0"]:
                p, trace = lab.run([CLI, "agent", "model-switch", addr, "--apply"])
                assert p.returncode and not net(trace, "external", "name", "loopback")
            proof(
                "M44",
                start,
                "selection",
                "dry-run private, explicit loopback approval, refuse changed identity and external destinations",
                ok["epoch"],
            )


def failures():
    start = time.monotonic()
    with (
        Lab() as lab,
        worker("OK", "A") as a,
        worker("OK", "OK", [call("list_files")]) as b,
    ):
        invoke(lab, "pin", "p" * 1000)
        invoke(lab, "model-switch", str(a.server_port), "--apply")
        with contextlib.closing(
            sqlite3.connect(next(lab.sessions.rglob("history.sqlite")))
        ) as db:
            prior = rows(db)
            args = ["model-switch", str(b.server_port), "--apply"]
            b.window = 256
            invoke(lab, *args, error="short by")
            b.window = 32768
            db.execute(
                "create trigger fail before insert on journal begin select raise(abort,'commit fault'); end"
            )
            invoke(lab, *args, error="commit fault")
            db.execute("drop trigger fail")
            invoke(lab, *args, error="tool")
            assert rows(db) == prior
            assert invoke(lab, "run", "still A")["answer"] == "A"
            assert invoke(lab, "migrate", "--dry-run")["open_effects"] == 0
            proof(
                "MA10-rollback",
                start,
                "failures",
                "small context, SQL abort and tool in probe leave previous binding",
                len(prior),
            )


def profiles():
    start = time.monotonic()
    replies = ["OK"] * 100
    with (
        Lab() as lab,
        worker(*replies) as a,
        worker(*replies) as b,
        worker(*replies) as c,
    ):
        b.identity, c.identity = "short", "text"
        b.window = c.window = 4096
        b.render = lambda req: (
            "\n".join(f"[{m['role']}] {m['content']}" for m in req["messages"])
            + " [end]"
        )
        c.render = lambda req: "\n".join(
            f"{m['role']}: {m['content']}" for m in req["messages"]
        )
        invoke(lab, "pin", "Keep this marker.")
        cycle = [a, b, a, b, c] * 20
        lines = [switch(h) for h in cycle] + ["/quit"]
        p = subprocess.run(
            [CLI, "agent", "chat", "--json", "--per-call", "96"],
            cwd=lab.project,
            env=lab.env,
            text=True,
            capture_output=True,
            check=True,
            input="\n".join(lines) + "\n",
            timeout=60,
        )
        reports = [json.loads(line) for line in p.stdout.splitlines()]
        assert len(reports) == 100
        for seq, (report, h) in enumerate(zip(reports, cycle, strict=True), start=3):
            assert report["data"]["applied"] and report["data"]["epoch"] == seq, report
            assert report["data"]["plan"]["window"] == h.window
            assert report["data"]["to"] == f"127.0.0.1:{h.server_port}"
        assert (
            reports[0]["data"]["cold_prefill_tokens"]
            < reports[1]["data"]["cold_prefill_tokens"]
        )
        assert reports[4]["data"]["changes"]["tools"]["to"] is False
        assert reports[5]["data"]["changes"]["tools"]["to"] is True
        assert sum(len(h.seen) for h in (a, b, c)) == 100
        assert invoke(lab, "migrate", "--dry-run")["open_effects"] == 0
        assert invoke(lab, "recall")["pins"] == ["Keep this marker."]
        proof(
            "MA10-profiles",
            start,
            "profiles",
            "100 switches across long, short serial, and text-only loopback profiles, same pin",
            [h.identity for h in cycle],
        )


if __name__ == "__main__":
    CLI = Path(sys.argv[1]).resolve()
    BUILD = sha(CLI)
    for check in [streams, receipt, stop, selection, failures, profiles]:
        check()
