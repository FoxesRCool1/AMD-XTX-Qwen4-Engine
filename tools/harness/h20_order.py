"""Control ordering with a paused final SSE frame and a blocked side stream."""
import json
import os
import threading
from http.server import ThreadingHTTPServer
from types import SimpleNamespace

from h20_client_test import Fixture, render
from h20_gpu import Record, chat


class FinalToken(Fixture):
    def do_POST(self):
        if self.path != "/v1/chat/completions":
            return super().do_POST()
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.server.delay:
            if body.get("h20_side"):
                self.server.arrived.set()
            else:
                self.server.waiting.set()
                assert self.server.admit.wait(10)
                if self.server.delay == "refused":
                    self.send_error(503, "Main refused")
                    return
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()

        def emit(delta, reason=None):
            event = {"choices": [{"delta": {"content": delta}, "finish_reason": reason}]}
            if body.get("h20_side") and hasattr(self.server, "untrusted_review"):
                event["review"] = self.server.untrusted_review
            if reason:
                event["usage"] = {"prompt_tokens": len(render(body).encode()), "completion_tokens": 1}
            self.wfile.write(("data: " + json.dumps(event) + "\n\n").encode())
            self.wfile.flush()

        if body.get("h20_side"):
            self.server.sides.append(body)
            if len(self.server.sides) == 1:
                emit("QUARTZ")
                assert self.server.side.wait(15)
                if getattr(self.server, "truncate_review", False):
                    # End the socket in the middle of untrusted metadata.
                    self.wfile.write(b'data: {"review":{"approved":true,"action":"')
                    return
                emit(' {"action":"push","kind":"conflict","check":"verify_kv_format"}')
            else:
                emit("SECOND")
        else:
            self.server.main.append(body)
            if len(self.server.main) == 1:
                if self.server.delay:
                    assert self.server.main_done.wait(10)
                emit("LAST")
                assert self.server.main_done.wait(15)
            else:
                emit("NEXT")
        emit("", "stop")
        self.wfile.write(b"data: [DONE]\n\n")


def admission(srv, proxy, mode):
    opts = SimpleNamespace(cli=os.getenv("HARNESS_CLI", "target/release/crimson"), timeout=25)
    srv.delay = mode
    for event in (srv.admit, srv.waiting, srv.arrived):
        event.clear()
    with chat(opts, proxy) as (_, send, _, wait):
        send("Hold the main prompt.")
        wait("request")
        assert srv.waiting.wait(5)
        assert proxy.bodies[0]["h20_admit"] is True
        send("/btw Which option?")
        assert wait("live")["state"] == "side"
        send("/status")
        assert wait("live")["state"] == "status"
        assert not srv.arrived.wait(.2) and len(proxy.bodies) == 1
        srv.admit.set()
        if mode == "refused":
            try:
                wait("side_text")
            except RuntimeError as err:
                assert str(err) == "side_failed", err
            else:
                raise AssertionError("an unadmitted main request exposed its side stream")
            assert not srv.arrived.is_set() and len(proxy.bodies) == 1
            print(json.dumps(dict(admission=mode, side_calls=0)))
            return
        assert wait("side_text") == "QUARTZ"
        srv.side.set()
        assert "h20_admit" not in srv.sides[0]
        assert wait("live")["state"] == "side_done"
        srv.main_done.set()
        assert wait("text") == "LAST"
        wait("result")
        print(json.dumps(dict(admission="delayed", before_headers=0, before_text=1)))
    srv.delay = False
    srv.main.clear()
    srv.sides.clear()
    srv.main_done.clear()
    srv.side.clear()


def exercise(srv, proxy):
    opts = SimpleNamespace(cli=os.getenv("HARNESS_CLI", "target/release/crimson"), timeout=25)
    with chat(opts, proxy) as (_, send, read, wait):
        send("Answer once.")
        assert wait("text") == "LAST"
        send("/btw Which option?")
        assert wait("side_text") == "QUARTZ"
        send("/btw Explain /stop")
        second = wait("live")
        assert second["state"] == "side"
        for _ in range(100):
            send("/status")
        replies = [wait("live") for _ in range(100)]
        assert [r["id"] for r in replies] == list(range(3, 103))
        assert all(r["state"] == "status" and r["job"] == second["job"] for r in replies)
        assert len(srv.sides) == 1
        srv.side.set()
        answer = []
        done = []
        while len(done) < 2:
            _, kind, data = read()
            if kind == "side_text":
                answer.append(data)
            if kind == "live":
                assert data["state"] == "side_done"
                done.append(data["id"])
        assert done == [1, 2] and "".join(answer).endswith("SECOND")
        assert "QUARTZ" in str(srv.sides[1])
        send("/live-plan")
        before = json.loads(wait("live")["text"])
        assert len(before["steps"]) == 1 and not before["stopped"]
        # Both arrived after the last visible token, before stream completion.
        # Routing is synchronous, so no outstanding decision can overtake them.
        send("/append Do the withdrawn task.")
        send("/withdraw 1")
        send("/append Only the retained task.")
        pending, cancelled, retained = (wait("live") for _ in range(3))
        assert [v["state"] for v in (pending, cancelled, retained)] == ["pending", "cancelled", "pending"]
        assert all(v["job"] == before["job"] for v in (pending, cancelled, retained))
        srv.main_done.set()
        starts = []
        while True:
            _, kind, data = read()
            if kind == "live" and data["state"] == "started":
                starts.append(data["id"])
            if kind == "result":
                break
        assert starts == [retained["id"]] and len(srv.main) == 2
        assert "Only the retained task." in str(srv.main[1]["messages"][-1])
        assert not any(v in str(srv.main) for v in ("QUARTZ", "verify_kv_format", "withdrawn task"))
        print(json.dumps(dict(job=before["job"], statuses=len(replies), sides=done,
                              cancelled=pending["id"], started=starts, main_calls=len(srv.main))))


if __name__ == "__main__":
    with ThreadingHTTPServer(("127.0.0.1", 0), FinalToken) as srv, \
            ThreadingHTTPServer(("127.0.0.1", 0), Record) as proxy:
        srv.main_done, srv.side = threading.Event(), threading.Event()
        srv.admit, srv.waiting, srv.arrived = (threading.Event() for _ in range(3))
        srv.main, srv.sides = [], []
        proxy.port = srv.server_port
        for server in (srv, proxy):
            threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            admission(srv, proxy, "refused")
            admission(srv, proxy, "delayed")
            exercise(srv, proxy)
        finally:
            srv.admit.set()
            srv.main_done.set()
            srv.side.set()
            for server in (srv, proxy):
                server.shutdown()
