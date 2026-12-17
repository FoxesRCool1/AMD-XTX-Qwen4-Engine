"""Observe a local model switch and hold the synthetic load probe for /append."""

import contextlib
import http.client
import json
import queue
import subprocess
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from h00_25_models import MODEL

COMMON = ["--seed", "11", "--per-call", "256", "--seconds", "120", "--non-stream"]


class Observe(BaseHTTPRequestHandler):
    """Count real loopback requests. Delay only the first load probe."""

    def log_message(self, *_):
        pass

    def forward(self):
        obs = self.server
        raw = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        assert self.path in {
            "/health",
            "/v1/models",
            "/apply-template",
            "/tokenize",
            "/v1/chat/completions",
        }
        body = json.loads(raw) if raw else {}
        obs.paths.append(self.path)
        if self.path == "/v1/chat/completions":
            obs.calls.append(body)
            if len(obs.calls) == 1:
                assert not body.get("tools") and body["messages"] == [
                    {"role": "user", "content": "Reply with only OK."}
                ]
                obs.arrived.set()
                assert obs.release.wait(30)
        with contextlib.closing(
            http.client.HTTPConnection("127.0.0.1", obs.port, timeout=120)
        ) as upstream:
            upstream.request(
                self.command,
                self.path,
                body=raw or None,
                headers={"Content-Type": "application/json"},
            )
            response = upstream.getresponse()
            data = response.read()
            self.send_response(response.status)
            self.send_header(
                "Content-Type", response.getheader("Content-Type", "application/json")
            )
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

    do_GET = do_POST = forward


@contextlib.contextmanager
def observe(port, hold=False):
    with ThreadingHTTPServer(("127.0.0.1", 0), Observe) as obs:
        obs.port = port
        obs.calls, obs.paths = [], []
        obs.arrived, obs.release = threading.Event(), threading.Event()
        if not hold:
            obs.release.set()
        thread = threading.Thread(target=obs.serve_forever, daemon=True)
        thread.start()
        try:
            yield obs
        finally:
            obs.release.set()
            obs.shutdown()
            thread.join(3)


class Live:
    def __init__(self, proc):
        self.proc = proc
        self.rows = queue.Queue()
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        for line in self.proc.stdout:
            self.rows.put(json.loads(line))
        self.rows.put({"event": "closed"})

    def send(self, line):
        print(line, file=self.proc.stdin, flush=True)

    def receive(self, kind="result"):
        while True:
            row = self.rows.get(timeout=135)
            event = row["event"]
            if event == "live":
                event = row["data"]["state"]
            if event == kind:
                return row["data"]
            assert event not in {"closed", "error", "result", "refused"}, (
                event,
                row.get("error"),
                list(row.get("data", {})),
            )

    def ask(self, line):
        self.send(line)
        return self.receive()


@contextlib.contextmanager
def chat(lab, cli, flags):
    with (
        (lab.root / "chat.txt").open("w+") as log,
        subprocess.Popen(
            [cli, "agent", "chat", "--events", *COMMON, *flags],
            env=lab.env | {"AMD_H20_LIVE": "rules", "AMD_ENGINE_MODEL": str(MODEL)},
            cwd=lab.project,
            stdin=-1,
            stdout=-1,
            stderr=log,
            text=True,
        ) as proc,
    ):
        try:
            client = Live(proc)
            yield client
            if proc.poll() is None:
                client.send("/quit")
            assert proc.wait(30) == 0
        except BaseException:
            log.seek(0)
            print("chat diagnostic", log.read()[-500:], file=sys.stderr)
            raise
        finally:
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(10)
                except subprocess.TimeoutExpired:
                    proc.kill()
