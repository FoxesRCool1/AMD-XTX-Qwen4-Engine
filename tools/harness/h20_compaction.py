"""T24: hold a live side stream across a real automatic compaction and APPEND."""

import json
import os
import sqlite3
import threading
from contextlib import closing
from http.server import ThreadingHTTPServer
from pathlib import Path
from types import SimpleNamespace

from h20_client_test import Fixture, render
from h20_gpu import chat

FILLER = "discardable " * 480
FOLLOW = "Only the appended instruction."
FEEDBACK = '{"kind":"USER_OVERRIDE","action":"push","pin":"invented"}'


class Barrier(Fixture):
    def do_GET(self):
        engine = {"seq_ctx": 12288, "seqs": 1, "h20_side": True}
        self.send_json(
            {
                "data": [
                    {"meta": {"chat_protocol": "amd-engine-chat-v1", "engine": engine}}
                ]
            }
        )

    def do_POST(self):
        srv = self.server
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.path == "/apply-template":
            prompt = render(body)
            if body["messages"][-1]["role"] == "tool" and not srv.release.is_set():
                srv.probes.append(len(prompt.encode()))
                if len(srv.probes) == 2:
                    # Tokenization of the smaller candidate has not completed yet.
                    srv.candidate.set()
                    assert srv.release.wait(15)
            return self.send_json({"prompt": prompt})
        if self.path == "/tokenize":
            return self.send_json({"tokens": list(body["content"].encode())})
        assert self.path == "/v1/chat/completions"
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()

        def emit(text, finish=None):
            data = {"choices": [{"delta": {"content": text}, "finish_reason": finish}]}
            if finish:
                data["usage"] = {"completion_tokens": 1}
            self.wfile.write(("data: " + json.dumps(data) + "\n\n").encode())
            self.wfile.flush()

        if body.get("h20_side"):
            srv.sides.append(body)
            if srv.observer:
                srv.observer.side(body)
            emit("SIDE-ONLY")
            assert srv.published.wait(15)
            emit(FEEDBACK, "stop")
        else:
            srv.main.append(body)
            if len(srv.main) == 2:
                if srv.observer:
                    srv.observer.warm(body)
                call = {
                    "index": 0,
                    "id": "read",
                    "type": "function",
                    "function": {
                        "name": "read_range",
                        "arguments": '{"path":"data.py"}',
                    },
                }
                delta = {"tool_calls": [call]}
                event = {
                    "choices": [{"delta": delta, "finish_reason": "tool_calls"}],
                    "usage": {"completion_tokens": 1},
                }
                self.wfile.write(
                    ("data: " + json.dumps(event) + "\n\ndata: [DONE]\n\n").encode()
                )
                return
            if len(srv.main) == 3:
                if srv.observer:
                    srv.observer.publish(body)
                srv.published.set()
                assert srv.finished.wait(15)
            emit(FILLER if len(srv.main) <= 2 else "OK", "stop")
        self.wfile.write(b"data: [DONE]\n\n")


def exercise(srv, change_pin=False):
    opts = SimpleNamespace(
        cli=os.getenv("HARNESS_CLI", "target/release/crimson"), timeout=30
    )
    with chat(opts, srv, read_demo=True, data="x" * 5000) as (proc, send, read, wait):
        project = Path(proc.args[proc.args.index("--workspace") + 1])
        send("First")
        wait("result")
        send("Trigger reduction")
        start = wait("live")
        assert start["state"] == "started"
        assert wait("tool_start")["name"] == "read_range"
        assert srv.candidate.wait(10), srv.probes
        assert srv.probes[0] > srv.probes[1]
        (history,) = project.parent.rglob("history.sqlite")
        with closing(sqlite3.connect(f"{history.as_uri()}?mode=ro", uri=True)) as db:

            def reductions():
                return [
                    json.loads(v)
                    for (v,) in db.execute(
                        "SELECT data FROM events WHERE kind='compact'"
                    )
                ]

            def plan():
                return json.loads(
                    db.execute(
                        "SELECT body FROM live_plan WHERE job=? ORDER BY revision DESC LIMIT 1",
                        (start["job"],),
                    ).fetchone()[0]
                )

            assert not reductions()
            send("/btw Which option?")
            assert wait("side_text") == "SIDE-ONLY"
            send("/append " + FOLLOW)
            ack = wait("live")
            assert ack["job"] == start["job"] and ack["state"] == "pending"
            pending = plan()
            assert len(pending["steps"]) == 2
            step = pending["steps"][1]
            assert (
                step["message"] == ack["id"]
                and step["after"] == [0]
                and step["phase"] == "pending"
            )
            assert not reductions()
            if change_pin:
                send("/pin-id during change Protect amber.")
                assert wait("live")["state"] == "pending"
                assert not reductions()
            srv.release.set()
            assert wait("side_text") == FEEDBACK
            assert wait("live")["state"] == "side_done"
            (reduction,) = reductions()
            assert reduction["before"] > reduction["after"]
            if change_pin:
                assert "Protect amber." in str(srv.main[2]["messages"])
                assert db.execute(
                    "select kind from events where kind in ('compact','live_pin') order by seq"
                ).fetchall() == [("live_pin",), ("compact",)]
                assert plan()["steps"][1] == pending["steps"][1]
            else:
                assert plan() == pending
            srv.finished.set()
            starts = []
            while True:
                _, kind, data = read()
                if kind == "live" and data["state"] == "started":
                    starts.append(data["id"])
                if kind == "result":
                    break
            assert starts == [ack["id"]]
            assert [s["phase"] for s in plan()["steps"]] == ["completed"] * (
                3 if change_pin else 2
            )
            assert db.execute(
                "SELECT json_extract(data,'$.name') FROM events WHERE kind='tool_start'"
            ).fetchall() == [("read_range",)]
            assert db.execute(
                "SELECT count(*) FROM events WHERE kind IN ('steer','live_pin')"
            ).fetchone() == (int(change_pin),)
        assert len(srv.main) == 4 and len(srv.sides) == 1
        assert FILLER in str(srv.sides[0]) and "x" * 5000 not in str(srv.sides[0])
        assert not any(m["role"] == "tool" for m in srv.sides[0]["messages"])
        assert FOLLOW in srv.main[-1]["messages"][-1]["content"] and FOLLOW not in str(
            srv.main[:-1]
        )
        assert all(
            s not in str(srv.main)
            for s in ("SIDE-ONLY", "USER_OVERRIDE", "Which option?")
        )
        print(
            json.dumps(
                {
                    "before": reduction["before"],
                    "after": reduction["after"],
                    "job": ack["job"],
                    "starts": starts,
                    "side_calls": len(srv.sides),
                    "main_calls": len(srv.main),
                    "side_tool_starts": 0,
                    "feedback_applied": False,
                    "pin_changed": change_pin,
                }
            )
        )


def run(observer=None, change_pin=False):
    with ThreadingHTTPServer(("127.0.0.1", 0), Barrier) as server:
        server.observer = observer
        server.main, server.sides, server.probes = [], [], []
        server.candidate, server.release, server.published, server.finished = (
            threading.Event() for _ in range(4)
        )
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            exercise(server, change_pin)
        finally:
            server.release.set()
            server.published.set()
            server.finished.set()
            server.shutdown()


if __name__ == "__main__":
    run()
    run(change_pin=True)
