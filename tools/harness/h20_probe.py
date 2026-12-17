"""Measure the real CLI and tokenizer through a loopback-only observing proxy."""
import argparse
import hashlib
import http.client
import http.server
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import time


def digest(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True).encode()).hexdigest()


def call(port, path, body=None):
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=600)
    conn.request("GET" if body is None else "POST", path,
                 None if body is None else json.dumps(body),
                 {"Content-Type": "application/json"})
    return conn.getresponse()


def tokens(port, body):
    prompt = json.load(call(port, "/apply-template", body))["prompt"]
    return json.load(call(port, "/tokenize", {"content": prompt, "parse_special": True}))["tokens"]


def measure_prefix(port, row, old, new, side):
    n = row["size"]
    prior, current = tokens(port, old), tokens(port, new)
    if len(prior) != n or len(current) != side["input"]:
        raise RuntimeError("tokenizer_mismatch")
    same = next((i for i, (x, y) in enumerate(zip(prior, current)) if x != y),
                min(n, len(current)))
    cached = side["cached"]
    stats = side.get("h20") or {}
    row.update(U=min(same, cached), first_diff=same, cached=cached,
               prefill=len(current)-cached, new_tokens=len(current)-same,
               old_replayed=max(0, same-cached) if same >= n-32 else None,
               backend_detail=stats, copied_bytes=stats.get("copied_bytes"),
               main_progress=(stats["main_end"]-stats["main_start"]
                              if "main_end" in stats and "main_start" in stats else None),
               queue_ms=side.get("queue_ms"), prompt_ms=side.get("prompt_ms"),
               prefix_hash=digest(prior))
    return stats


class Probe(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        self.forward(None)

    def do_POST(self):
        self.forward(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))

    def forward(self, body):
        port = self.server.port
        if self.path == "/v1/chat/completions":
            text = json.load(call(port, "/apply-template", body))["prompt"]
            ids = json.load(call(port, "/tokenize", {"content": text, "parse_special": True}))["tokens"]
            self.server.trace.append((ids, digest(body["messages"][0]), digest(body.get("tools"))))
        response = call(port, self.path, body)
        self.send_response(response.status)
        self.send_header("Content-Type", response.getheader("Content-Type", "application/json"))
        self.end_headers()
        while data := response.read1(65536):
            self.wfile.write(data)


def probe(opts, proxy, directory, n):
    workspace = directory / "project"
    workspace.mkdir(exist_ok=True)
    env = dict(os.environ, AMD_AGENT_HOME=str(directory / "sessions"))
    args = [opts.cli, "agent", "chat", "--events", "--workspace", str(workspace),
            "--port", str(proxy.server_port), "--session", f"size{n}", "--seed", "11",
            "--effort", "off", "--per-call", "128"]
    with subprocess.Popen(args, env=env, stdin=-1, stdout=-1, text=True) as proc:
        def send(text):
            start = time.monotonic()
            proc.stdin.write(text + "\n")
            proc.stdin.flush()
            first = None
            usage = None
            for line in proc.stdout:
                event = json.loads(line)
                if event["event"] == "error":
                    raise RuntimeError(event["error"])
                if event["event"] in ("text","side_text") and event["data"].strip() and first is None:
                    first = (time.monotonic() - start) * 1000
                if event["event"] in ("usage","side_usage"):
                    usage = event["data"]
                if event["event"] == "result":
                    return event["data"], first, usage
            raise RuntimeError("CLI closed")

        try:
            def prompt(repeat):
                return "Ignore this padding." + " t" * repeat + " Reply only OK. No tools."
            if not n:
                send(prompt(8))
                return len(proxy.trace[-1][0]) - 8
            send(prompt(n - proxy.overhead))
            old, system, tools = proxy.trace[-1]
            if len(old) != n:
                raise RuntimeError(f"expected {n} actual tokens, got {len(old)}")
            for op, cmd in [("add", "/pin Use Q8 for KV."), ("remove", "/unpin Use Q8 for KV."),
                            ("btw", "/btw What is Q8? One sentence."), ("resume", "")]:
                if op in ("add", "remove"):
                    send(cmd)
                data, ttft, usage = send(cmd if op == "btw" else "Reply only OK. No tools.")
                new, sys2, tools2 = proxy.trace[-1]
                same = next((i for i, (a, b) in enumerate(zip(old, new)) if a != b),
                            min(len(old), len(new)))
                cached = usage["cached"] if usage else data["usage"]["prompt_tokens_details"]["cached_tokens"]
                reused = min(cached, same)
                print(json.dumps(dict(size=n, op=op, N=len(old), U=reused, first_diff=same,
                                      prefix_loss=len(old)-reused, prefill=len(new)-cached,
                                      old_replayed=len(old)-reused if same == len(old) else None,
                                      cached=cached, input=len(new), system_same=system == sys2,
                                      tools_same=tools == tools2, prompt_hash=digest(new),
                                      output_hash=digest(data.get("answer")), ttft_ms=ttft)), flush=True)
                if op != "btw":
                    old, system, tools = new, sys2, tools2
        finally:
            proc.stdin.close()
            proc.wait(timeout=10)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", default="target/release/crimson")
    parser.add_argument("--port", type=int, default=8090)
    parser.add_argument("--sizes", nargs="+", type=int, default=[4096, 32768, 131072])
    options = parser.parse_args()
    with tempfile.TemporaryDirectory() as root, http.server.HTTPServer(("127.0.0.1", 0), Probe) as server:
        server.port = options.port
        server.trace = []
        config = json.load(call(options.port, "/v1/models"))["data"][0]["meta"]["engine"]
        print(json.dumps(dict(config=config, cli_sha256=hashlib.sha256(Path(options.cli).read_bytes()).hexdigest(),
                              seed=11, effort="off", diagnostic=True)), flush=True)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        server.overhead = probe(options, server, Path(root), 0)
        for size in options.sizes:
            probe(options, server, Path(root), size)
        server.shutdown()
