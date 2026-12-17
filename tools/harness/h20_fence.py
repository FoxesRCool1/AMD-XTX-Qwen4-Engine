"""XTX fault tests. Requires the disposable h20_fence.patch build and a fresh TMPDIR."""

import argparse
import http.client
import json
import os
import select
import signal
import tempfile
import threading
import time
from http.server import ThreadingHTTPServer
from pathlib import Path

import h20_compaction
from h20_gpu import Record
from h20_parity import payload, run
from h20_probe import call
from h20_stress import released
from terminal import Terminal


def emit(case, **data):
    print(json.dumps(dict(case=case, **data)), flush=True)


def until(test):
    deadline = time.monotonic() + 8
    while not test():
        if time.monotonic() >= deadline:
            raise TimeoutError("probe event missing")
        time.sleep(0.005)


def metrics():
    text = call(port, "/metrics").read().decode()
    return {
        k: int(v)
        for k, v in (
            line.split()
            for line in text.splitlines()
            if line.startswith("amd_engine_request") and "seconds" not in line
        )
    }


class Gate:
    def __init__(self):
        self.log = root / "server.log"
        self.offset = self.log.stat().st_size
        self.before = metrics()
        assert self.before["amd_engine_requests_pending"] == 0
        for path in ("resume", "armed", "arm", "pressure"):
            (root / path).unlink(missing_ok=True)

    def lines(self):
        with self.log.open() as f:
            f.seek(self.offset)
            return f.read()

    def hold(self):
        (root / "arm").touch()
        until(lambda: "probe: submitted" in self.lines())
        (slot,) = json.load(call(port, "/slots"))
        assert slot["is_processing"]

    def resume(self, closed=False):
        if closed:
            until(lambda: "probe: side_closed" in self.lines())
        lines = self.lines()
        assert "probe: observed" not in lines and "h20: " not in lines
        (root / "resume").touch()

    def verify(self, case, failures=0, **extra):
        with self.log.open() as f:
            f.seek(self.offset)
            row = released(f)
        until(lambda: metrics()["amd_engine_requests_pending"] == 0)
        lines = self.lines()
        assert "probe: timeout" not in lines and lines.count("h20: ") == 1
        assert row["released_pages"] > 0
        assert all(
            row[k + "_before"] == row[k + "_after"] for k in ("device", "buffers")
        )
        if case != "occupied":
            assert (
                lines.index("probe: submitted")
                < lines.index("probe: observed")
                < lines.index("h20: ")
            )
        if failures:
            assert (
                lines.count("probe: grew") == 2
                and lines.count("probe: refused_third") == 1
            )
            assert lines.index("probe: refused_third") < lines.index("h20: ")
        end = metrics()
        delta = {k: end[k] - v for k, v in self.before.items()}
        assert delta["amd_engine_request_failures_total"] == failures
        events = [
            line.split()[1] for line in lines.splitlines() if line.startswith("probe: ")
        ]
        emit(case, events=events, **row, **delta, **extra)
        return row | delta


class EditorProxy(Record):
    def forward(self, body):
        try:
            super().forward(body)
        except (BrokenPipeError, ConnectionResetError):
            if not self.server.stopping:
                raise


def editor():
    gate = Gate()
    with (
        tempfile.TemporaryDirectory() as td,
        ThreadingHTTPServer(("127.0.0.1", 0), EditorProxy) as proxy,
    ):
        proxy.stopping = False
        proxy.port, proxy.calibrating, proxy.bodies = port, False, []
        threading.Thread(target=proxy.serve_forever, daemon=True).start()
        t = Terminal(
            td,
            "--port",
            str(proxy.server_port),
            "--effort",
            "off",
            "--seed",
            "11",
            "--per-call",
            "512",
            w=156,
            h=42,
        )
        try:
            t.until("Ready", 10)
            t.send("Write a 350-word beginner tutorial about Vulkan. No tools.\r")
            t.until("Generating", 10)
            t.send(
                "/btw List all integers from one to thirty, separated by spaces. "
                "Digits only, no introduction. No tools.\r"
            )
            # The UI adds this prefix on the first side_text event. Main
            # deltas may split the sequence across several terminal rows.
            t.until("Side › ", 15)
            t.send("\x1b[200~/btw Grüße 水\nTeil e\u0301Z\x1b[201~\x1b[D")
            t.until("Teil e\u0301▏Z")
            t.resize(118, 35)
            t.until("\x1b[35;1H")
            t.until("Teil e\u0301▏Z")
            t.send("ä")
            t.until("Teil e\u0301ä▏Z")
            gate.hold()
            assert metrics()["amd_engine_requests_pending"] == 2
            t.send("\r")
            t.until("Side question received")
            gate.resume()
            # Keep consuming redraws while both streams run. Otherwise a full
            # PTY can stop the client from submitting the queued question.
            def completed():
                if select.select([t.master], [], [], 0)[0]:
                    t.data += os.read(t.master, 65536)
                return gate.lines().count("h20: ") == 2

            until(completed)
            proxy.stopping = True
            t.send("/stop\r")
            t.until("Dispatch locked")
            t.until("Step 0 Cancelled", 10)
            until(lambda: metrics()["amd_engine_requests_pending"] == 0)
            main, first, second = proxy.bodies
            assert "h20_side" not in main and first["h20_side"] == second["h20_side"]
            expected = "Grüße 水\nTeil e\u0301äZ"
            text = second["messages"][-1]["content"]
            assert text.endswith("Question: " + expected) and text.count(expected) == 1
            assert all(
                expected not in m["content"]
                for b in (main, first)
                for m in b["messages"]
            )
            assert "probe: timeout" not in gate.lines()
            emit(
                "resize",
                pending_streams=2,
                cursor=True,
                pasted_once=True,
                side_requests=2,
            )
        finally:
            (root / "resume").touch()
            proxy.shutdown()
            t.close()


def close_ui():
    gate = Gate()
    with tempfile.TemporaryDirectory() as td:
        t = Terminal(
            td,
            "--port",
            str(port),
            "--effort",
            "off",
            "--seed",
            "11",
            "--per-call",
            "512",
            w=156,
            h=42,
        )
        closed = False
        try:
            t.until("Ready", 10)
            t.send("Write a 350-word beginner tutorial about Vulkan. No tools.\r")
            t.until("Generating", 10)
            t.send(
                "/btw List all integers from one to five hundred, separated by spaces. "
                "Digits only, no introduction. No tools.\r"
            )
            # The UI adds this prefix on the first side_text event. Main
            # deltas may split the sequence across several terminal rows.
            t.until("Side › ", 15)
            gate.hold()
            os.close(t.master)
            closed = True
            code = t.proc.wait(timeout=4)
            assert code == -signal.SIGHUP
            gate.resume(closed=True)
            row = gate.verify("hangup", pty_exit=code, side_visible=True)
            assert (
                row["cancelled"] and row["amd_engine_requests_disconnected_total"] == 2
            )
        finally:
            if not closed:
                os.close(t.master)
            os.close(t.slave)
            if t.proc.poll() is None:
                t.proc.kill()
                t.proc.wait()


def pressure(interrupt):
    main = payload(
        [
            {
                "role": "user",
                "content": "Ignore padding."
                + " t" * 4096
                + " List the integers 1 through 200 separated by spaces. No introduction.",
            }
        ],
        96,
    )
    side = dict(
        payload(
            [
                *main["messages"],
                {
                    "role": "user",
                    "content": "Ignore padding." + " z" * 1290 + " Reply only OK.",
                },
            ],
            16,
        ),
        h20_side=2048,
    )
    run(port, main)
    ref = run(port, main)
    gate = Gate()
    (root / "pressure").touch()

    def refuse():
        (slot,) = json.load(call(port, "/slots"))
        assert slot["is_processing"]
        with call(port, "/v1/chat/completions", side) as resp:
            body = resp.read()
            assert b"side allocation refused" in body and b'"delta"' not in body, (
                resp.status
            )

    if interrupt:
        client = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
        try:
            (root / "arm").touch()
            client.request(
                "POST",
                "/v1/chat/completions",
                json.dumps(side),
                {"Content-Type": "application/json"},
            )
            until(lambda: "probe: submitted" in gate.lines())
        finally:
            client.close()
        gate.resume(closed=True)
        gate.verify("disconnect_prefill", failures=1, closed_before_usage=True)
        result = run(port, main)
    else:
        result = run(port, main, refuse)
        gate.verify("occupied", failures=1, no_delta=True)
    assert all(result[k] == ref[k] for k in ("content_sha256", "count", "reason"))
    assert result["cached"] == ref["cached"]
    emit(
        "resume",
        interrupted=interrupt,
        equal=True,
        count=result["count"],
        cached=result["cached"],
    )


class Compaction:
    """Mirror the real CLI snapshots onto the worker. Fixture controls tool events."""

    def warm(self, body):
        self.gate = Gate()
        self.old = dict(body, stream=False, max_tokens=8, temperature=0)
        self.old.pop("stream_options", None)
        assert call(port, "/v1/chat/completions", self.old).status == 200

    def side(self, body):
        self.branch = dict(body, stream=False, max_tokens=8, temperature=0)
        self.branch.pop("stream_options", None)
        self.sock = http.client.HTTPConnection("127.0.0.1", port, timeout=15)
        (root / "arm").touch()
        self.sock.request(
            "POST",
            "/v1/chat/completions",
            json.dumps(self.branch),
            {"Content-Type": "application/json"},
        )
        until(lambda: "probe: submitted" in self.gate.lines())

    def publish(self, body):
        new = dict(body, stream=True, max_tokens=8, h20_admit=True, temperature=0)
        assert new["messages"] != self.old["messages"]
        with call(port, "/v1/chat/completions", new) as response:
            assert response.status == 200
            assert metrics()["amd_engine_requests_pending"] == 2
            self.gate.resume()
            with self.sock.getresponse() as answer:
                assert answer.status == 200
                private = json.load(answer)
            self.sock.close()
            stream = response.read()
            assert b"data: [DONE]" in stream and b'"error"' not in stream
        row = self.gate.verify("compaction", admitted_while_held=True)
        assert not row["cancelled"]
        cold = dict(self.branch, cache_prompt=False)
        del cold["h20_side"]
        independent = json.load(call(port, "/v1/chat/completions", cold))
        assert independent["choices"] == private["choices"]
        assert private["usage"]["prompt_tokens_details"]["cached_tokens"] == row["fork"]
        emit("snapshot", cold_choices_equal=True, fork=row["fork"])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument(
        "cases",
        nargs="+",
        choices=["occupied", "disconnect", "hangup", "compact", "editor"],
    )
    args = parser.parse_args()
    port = args.port
    root = Path(os.environ["TMPDIR"])
    if not (
        root.resolve().is_relative_to(Path("target").resolve())
        and "instrument" in os.environ["DECISION_SERVER"]
        and (root / "server.log").exists()
    ):
        parser.error(
            "requires a disposable instrumented worker and TMPDIR under target/"
        )
    for case in args.cases:
        try:
            if case == "editor":
                editor()
            elif case == "compact":
                h20_compaction.run(Compaction())
            elif case == "hangup":
                close_ui()
            else:
                pressure(case == "disconnect")
        finally:
            (root / "resume").touch()
