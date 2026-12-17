"""Simulate the GPU-facing protocol only. These rows never enter a benchmark report."""
import io
import json
import os
import threading
import time
from contextlib import redirect_stdout
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from types import SimpleNamespace

from h20_append import measure
from h20_blocked import demo
from h20_gpu import Record, trial
from h20_matrix import schedule
from h20_parity import parity


def render(body):
    return json.dumps(body["messages"]).replace(" t", "~")


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def send_json(self, data):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(json.dumps(data).encode())

    def do_GET(self):
        self.send_json({"data": [{"meta": {"chat_protocol": "amd-engine-chat-v1", "engine": {"seq_ctx": 262144, "seqs": 1,
                                                      "h20_side": True}}}]})

    def do_POST(self):
        data = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.path == "/apply-template":
            return self.send_json({"prompt": render(data)})
        if self.path == "/tokenize":
            return self.send_json({"tokens": list(data["content"].encode())})
        assert self.path == "/v1/chat/completions"
        if data.get("stream") is False:
            assert data["max_tokens"] == 1
            return self.send_json({"usage": {"prompt_tokens": len(render(data).encode())}})
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        side = "h20_side" in data
        size = len(render(data).encode())
        cached = min(size - 1, 4094) if data.get("cache_prompt", True) else 0
        timings = {"prefix_n": cached, "prompt_n": size-cached}
        if side:
            timings["h20"] = {"main_start": 4096, "main_end": 4101, "copied_bytes": 100}
        def emit(delta):
            self.wfile.write(("data: " + json.dumps(delta) + "\n\n").encode())
            self.wfile.flush()
        emit({"choices": [{"delta": {"content": " "}}]})
        if not side and size == 4096:
            time.sleep(.08)
            emit({"choices": [{"delta": {"content": "A"}}]})
            time.sleep(.15)
        truncated = getattr(self.server, "truncate", False)
        finish = "length" if truncated and (not side or truncated != "main") else "stop"
        emit({"choices": [{"delta": {"content": "B"}, "finish_reason": finish}],
              "usage": {"prompt_tokens": size, "completion_tokens": 2,
                        "prompt_tokens_details": {"cached_tokens": cached}},
              "timings": timings})
        self.wfile.write(b"data: [DONE]\n\n")


class Blocked(Fixture):
    def do_POST(self):
        if self.path != "/v1/chat/completions":
            return super().do_POST()
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        last = body["messages"][-1]
        reason = "stop"
        if body.get("h20_side"):
            delta = {"content": "OpenGL."}
        elif last["role"] == "tool":
            assert "AMETHYST" in str(last)
            delta = {"content": "AMETHYST"}
        elif "correct.txt" in last["content"]:
            reason = "tool_calls"
            delta = {"tool_calls": [{"index": 0, "id": "read1", "type": "function",
                                     "function": {"name": "read_range", "arguments":
                                                  json.dumps({"path": "correct.txt"})}}]}
        else:
            delta = {"content": "JADE" if "JADE" in last["content"] else "OK"}
        event = {"choices": [{"delta": delta, "finish_reason": reason}],
                 "usage": {"completion_tokens": 1}}
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.wfile.write(("data: " + json.dumps(event) + "\n\ndata: [DONE]\n\n").encode())


def run():
    with ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as srv, \
            ThreadingHTTPServer(("127.0.0.1", 0), Record) as proxy:
        for obj in (srv, proxy):
            threading.Thread(target=obj.serve_forever, daemon=True).start()
        proxy.port = srv.server_port
        # The synthetic control validates the stream parser and hashing.
        # It cannot establish numeric parity on a GPU.
        print("fixture hash comparison", flush=True)
        assert parity(srv.server_port, 4096)
        opts = SimpleNamespace(cli=os.getenv("HARNESS_CLI", "target/release/crimson"), timeout=12)
        opts.revision = "fixture"
        for load in ("decode", "tool"):
            if load != "tool" or not os.getenv("CLI_HTTP_ONLY"):
                measure(opts, proxy, 4096, load, 2)
        srv.truncate = True
        capture = io.StringIO()
        try:
            with redirect_stdout(capture):
                measure(opts, proxy, 4096, "decode", 2)
        except RuntimeError as err:
            assert str(err) == "error_length"
        else:
            raise AssertionError("length cut reported as successful")
        finally:
            srv.truncate = False
        first, last, outcome = map(json.loads, capture.getvalue().splitlines())
        assert first["message"] != last["message"] == outcome["message"]
        assert outcome["main"] == "failed" and outcome["phase"] == "blocked"
        assert outcome["started"] == [] and outcome["subsequent_calls"] == 0
        assert outcome["withdrawn"] == 1
        lengths = {}
        for row in schedule():
            if row["arm"] != "candidate" or row["index"] != 0 or row["size"] != 4096:
                continue
            if row["load"] == "tool" and os.getenv("CLI_HTTP_ONLY"):
                continue
            trial(opts, proxy, row, lengths)
            assert row["N"] == 4096 and row["isolated"] and row["U"] >= 4050, row
            if row["op"] in ("btw", "automatic"):
                assert row["ttft_ms"] > 0 and row["main_progress"] == 5
            print("fixture", row["run"], "ok", flush=True)
        row = next(r for r in schedule() if r["run"] == "4096-decode-btw-0-candidate")
        srv.truncate = "main"
        try:
            trial(opts, proxy, row, lengths)
        except RuntimeError as err:
            assert str(err) == "error_length"
            assert row["ttft_ms"] > 0 and row["side_done"] and row["side_cached"] > 0
            assert row["main_progress"] == 5 and row["U"] >= 4050
            assert "next_main_cached" not in row and "isolated" not in row
        else:
            raise AssertionError("late Main failure counted as success")
        finally:
            srv.truncate = False
        opts.warm_prefill = True
        opts.port = srv.server_port
        for rewrite in (False, True):
            opts.rewrite_tail = rewrite
            row = next(r for r in schedule() if r["run"] == "4096-prefill-btw-0-candidate")
            trial(opts, proxy, row, lengths)
            assert row["warmed_prompt"] == 4096-512 and row["N"] == 4096
            assert row["prefill_verified"] is False
        if not os.getenv("CLI_HTTP_ONLY"):
            with ThreadingHTTPServer(("127.0.0.1", 0), Blocked) as blocked:
                threading.Thread(target=blocked.serve_forever, daemon=True).start()
                proxy.port = blocked.server_port
                try:
                    demo(opts, proxy)
                finally:
                    blocked.shutdown()
        for obj in (srv, proxy):
            obj.shutdown()


if __name__ == "__main__":
    run()
