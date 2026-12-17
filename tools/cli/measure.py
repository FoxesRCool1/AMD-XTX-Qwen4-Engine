"""Host measurements only. Feed the release CLI deterministic SSE, never contact a model."""
import argparse
import json
import os
from pathlib import Path
import statistics
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from terminal import Terminal, BIN, ESC, F5


class Replay(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def send(self, value):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps(value).encode())

    def do_GET(self):
        self.send({"data": [{"id": "fixture", "meta": {"chat_protocol": "amd-engine-chat-v1", "engine": {"seq_ctx": 131072, "seqs": 1}}}]})

    def do_POST(self):
        request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.path == "/apply-template":
            return self.send({"prompt": "fixture"})
        if self.path == "/tokenize":
            return self.send({"tokens": [1]})
        assert self.path == "/v1/chat/completions"
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()

        def event(delta, finish=None):
            data = {"choices": [{"delta": delta, "finish_reason": finish}]}
            if finish:
                data["usage"] = {"prompt_tokens": 1, "completion_tokens": 1}
            self.wfile.write(b"data: " + json.dumps(data).encode() + b"\n\n")
        if request["messages"][-1]["role"] == "user":
            event({"content": "history line\n" * 10000})
            event({"tool_calls": [{"index": 0, "id": "a", "function": {
                "name": "list_files", "arguments": "{}"}}]}, "tool_calls")
            self.wfile.write(b"data: [DONE]\n\n")
            return
        start = time.monotonic()
        try:
            event({"content": "stream open\n"})
            for i in range(self.server.rate * 18):
                time.sleep(max(0, start + i / self.server.rate - time.monotonic()))
                event({"content": "ok\n" if i % 25 == 0 else "ok "})
            event({}, "stop")
            self.wfile.write(b"data: [DONE]\n\n")
        except (BrokenPipeError, ConnectionResetError):
            pass


def usage(pid):
    fields = {}
    for fname in ["smaps_rollup", "status"]:
        for line in Path(f"/proc/{pid}/{fname}").read_text().splitlines():
            if line.split(":")[0] in ["Private_Clean", "Private_Dirty", "VmHWM"]:
                fields[line.split(":")[0]] = int(line.split()[1])
    stat = Path(f"/proc/{pid}/stat").read_text().split()
    return {"private_kib": fields["Private_Clean"] + fields["Private_Dirty"],
            "peak_rss_kib": fields["VmHWM"], "cpu": (int(stat[13]) + int(stat[14])) / os.sysconf("SC_CLK_TCK")}


def elapsed(start):
    return round((time.perf_counter_ns() - start) / 1e6, 4)


def run(root, server, idle):
    args = ["--port", str(server.server_port)]
    term = Terminal(root, *args, w=120, h=40)
    try:
        term.until("fixture  auto")
        plain = subprocess.Popen([BIN, "agent", "chat", "--plain", "--workspace", term.workspace,
                                  "--session", "plain", *args], env=term.env,
                                 stdin=subprocess.PIPE, stdout=subprocess.DEVNULL)
        try:
            if idle:
                time.sleep(1)
                before = usage(term.proc.pid)
                start = time.monotonic()
                time.sleep(idle)
                after = usage(term.proc.pid)
                print(json.dumps({"idle_pct": (after["cpu"]-before["cpu"])*100/(time.monotonic()-start),
                                  "seconds": idle, "plain": usage(plain.pid), "tui": after}), flush=True)
            plain.stdin.write(b"load\n")
            plain.stdin.flush()
            term.send("load\r")
            term.until("stream open")
            inputs, menu, status, direct = [], [], [], []
            for i in range(200):
                if i % 20 == 10:
                    term.resize(80 if i % 40 == 10 else 120, 24 if i % 40 == 10 else 40)
                s = f"X{i:03}"
                start = time.perf_counter_ns()
                term.send(b"\x15" + s.encode())
                term.until("> " + s + "▏")
                inputs.append(elapsed(start))
                if i % 2:
                    start = time.perf_counter_ns()
                    term.send(F5)
                    term.until("Undo previous settings")
                    menu.append(elapsed(start))
                    term.send(ESC)
                    term.until("Generating")
                # Measure the index and host proof separately from frame output.
                import sqlite3
                db = next((root / "sessions").glob("*/test/history.sqlite"))
                start = time.perf_counter_ns()
                with sqlite3.connect(f"file:{db}?mode=ro", uri=True) as con:
                    read, = con.execute("select summary from reports join active using(branch)").fetchone()
                    assert not json.loads(read)["current"]
                con.close()
                status.append(elapsed(start))
                start = time.perf_counter_ns()
                result = subprocess.check_output(
                    [BIN, "agent", "run", "--workspace", term.workspace, "--session", "test",
                     "--json", "Hast du das getestet?"], env=term.env, timeout=3)
                assert not json.loads(result)["data"]["current"]
                direct.append(elapsed(start))
            term.send(ESC)
            term.until("cancelled")
            rows = {"inputs": inputs, "cold_f5": menu[0], "menu": menu, "index": status, "direct": direct,
                    "plain": usage(plain.pid), "tui": usage(term.proc.pid), "rate": server.rate}
            rows["p95"] = {k: statistics.quantiles(rows[k], n=100)[94] for k in ("inputs", "menu", "index", "direct")}
            print(json.dumps(rows), flush=True)
        finally:
            plain.terminate()
            plain.wait(timeout=3)
    finally:
        term.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--idle", type=int, default=60)
    args = parser.parse_args()
    with ThreadingHTTPServer(("127.0.0.1", 0), Replay) as srv:
        threading.Thread(target=srv.serve_forever, daemon=True).start()
        for rate in [300, 600]:
            srv.rate = rate
            with tempfile.TemporaryDirectory() as path:
                run(Path(path), srv, args.idle if rate == 300 else 0)
        srv.shutdown()
