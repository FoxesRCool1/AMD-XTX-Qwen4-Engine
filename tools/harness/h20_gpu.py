"""Client clock and exact token probe. Point only at a dedicated loopback test server."""
import argparse
import contextlib
import hashlib
import json
import os
import queue
import signal
import subprocess
import sys
import tempfile
import threading
import time
from http.server import ThreadingHTTPServer
from pathlib import Path

from h20_matrix import schedule
from h20_probe import Probe, call, measure_prefix, tokens

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "cli"))
from h20_gate import GATE, stopped_check

QUESTIONS = ("Why use Vulkan?", "What is an alternative?", "What does Q8 mean?")

def category(state, message):
    # Never echo the prompt or arbitrary backend diagnostics into a result.
    for code, part in (
        ("length", "incomplete response (length)"), ("timeout", "timed out"),
        ("tool_call", "side tool call discarded"), ("no_text", "no visible text"),
        ("stale", "snapshot too old"), ("owner", "belongs to another session"),
        ("checkpoint", "no common recurrent"), ("budget", "side suffix exceeds"),
        ("allocation", "side allocation refused"), ("ring", "ring guard"),
        ("snapshot", "no validated dialog snapshot"),
    ):
        if part in message:
            return state + "_" + code
    return state


class Record(Probe):
    # Keep only references until the trial is over. No tokenization or
    # diagnostic calls on the path from client submission to first text.
    def forward(self, body):
        if self.path == "/v1/chat/completions":
            if self.server.calibrating:
                self.server.sizing = body
                # The CLI already counted the exact rendered request. Never
                # run generation (or a tool) on the short sizing prompt.
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.end_headers()
                self.wfile.write(b'data: {"choices":[{"delta":{"content":"OK"},'
                                 b'"finish_reason":"stop"}],"usage":{"completion_tokens":1}}'
                                 b'\n\ndata: [DONE]\n\n')
                return
            self.server.bodies.append(body)
        response = call(self.server.port, self.path, body)
        self.send_response(response.status)
        self.send_header("Content-Type", response.getheader("Content-Type", "application/json"))
        self.end_headers()
        while data := response.read1(65536):
            self.wfile.write(data)


@contextlib.contextmanager
def chat(opts, proxy, *, calibrating=False, read_demo=False, data=None):
    with tempfile.TemporaryDirectory() as d:
        path = Path(d)
        workspace = path / "project"
        workspace.mkdir()
        (workspace / "test_gate.py").write_text(GATE)
        if data is not None:
            (workspace / "data.py").write_text(data)
        if read_demo:
            (workspace / "correct.txt").write_text("AMETHYST\n")
        env = dict(os.environ, AMD_AGENT_HOME=str(path / "sessions"), AMD_H20_LIVE="rules")
        proxy.bodies = []
        proxy.calibrating = calibrating
        args = [opts.cli, "agent", "chat", "--events", "--workspace", str(workspace),
                "--port", str(proxy.server_port), "--seed", "11", "--check", "python",
                "--effort", "off", "--per-call", "512", "--seconds", str(opts.timeout)]
        proc = subprocess.Popen(args, env=env, stdin=-1, stdout=-1, stderr=subprocess.DEVNULL)
        events = queue.Queue()

        def feed():
            for line in proc.stdout:
                event = json.loads(line)
                events.put((time.monotonic_ns(), event))
            events.put((0, {"event": "closed"}))

        threading.Thread(target=feed, daemon=True).start()

        def send(text):
            start = time.monotonic_ns()
            proc.stdin.write((text + "\n").encode())
            proc.stdin.flush()
            return start

        end = time.monotonic() + opts.timeout

        def read():
            now, event = events.get(timeout=max(0, end - time.monotonic()))
            read.seq = event.get("seq")
            if event["event"] in ("closed", "error") or (event["event"] == "tool_start" and not read_demo):
                raise RuntimeError(category(event["event"], event.get("error", "")))
            data = event.get("data")
            if event["event"] == "live" and data["state"] in ("side_failed", "refused", "clarify"):
                raise RuntimeError(category(data["state"], data["text"]))
            return now, event["event"], data

        read.sessions = path / "sessions"

        def wait(kind):
            while True:
                _now, k, v = read()
                if k == kind:
                    return v
                if k == "result":
                    raise RuntimeError("ended_before_" + kind)

        try:
            yield proc, send, read, wait
        finally:
            proc.stdin.close()
            try:
                proc.wait(timeout=3)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()
            proc.stdout.close()


def prepare(send, wait, row, repeat):
    pin = "Prefer Q8 for KV."
    if row["op"] == "remove":
        send("/pin " + pin)
        wait("result")
    prompt = "Ignore padding." + " t" * repeat
    if row["load"] == "decode":
        words = row.get("words", 250)
        prompt += (f" Respond directly in plain text without tools. Write a {words}-word"
                   " tutorial explaining how Vulkan uses command buffers. Begin now.")
    else:
        prompt += " No tools. Reply only OK."
    send(prompt)
    return wait("request")["input"]


def warm_prefix(opts, proxy, row):
    # Give the next real submission a fresh tail even on retry. Do not
    # time a cold model load or a full 128K prefill as the warm case.
    with chat(opts, proxy, calibrating=True) as (_, send, _, wait):
        length = prepare(send, wait, row, 12)
        wait("result")
    short = proxy.sizing
    last = short["messages"][-1]
    row["prefill_setup"] = "rewrite" if opts.rewrite_tail else "extend"
    if not opts.rewrite_tail:
        # A partial user turn ending in padding shares the entire text
        # prefix. Keeping its trailing instruction instead is a rewrite.
        original = last["content"]
        last["content"] = original.replace(" No tools. Reply only OK.", "", 1)
        assert last["content"] != original
        length = len(tokens(opts.port, short))
    count = row["size"] - length - 512
    assert count > 0 and "Ignore padding." in last["content"]
    last["content"] = last["content"].replace("Ignore padding.", "Ignore padding." + " t"*count, 1)
    short.update(stream=False, max_tokens=1)
    short.pop("stream_options", None)
    answer = json.load(call(opts.port, "/v1/chat/completions", short))
    row["warmed_prompt"] = answer["usage"]["prompt_tokens"]
    assert row["warmed_prompt"] == row["size"] - 512


def trial(opts, proxy, row, lengths):
    load, op, n = row["load"], row["op"], row["size"]
    key = (n, load == "decode", op == "remove")
    if key not in lengths:
        with chat(opts, proxy, calibrating=True) as (_, send, _, wait):
            actual = prepare(send, wait, row, 12)
            wait("result")
            lengths[key] = n - actual + 12
    if load == "prefill" and getattr(opts, "warm_prefill", False):
        warm_prefix(opts, proxy, row)
    ask = op in ("btw", "automatic")
    q = QUESTIONS[row["index"] % len(QUESTIONS)] + f" One sentence. Trial {row['index']+6}."
    cmd = {"btw": "/btw " + q, "automatic": q, "add": "/pin Prefer Q8 for KV.",
           "remove": "/unpin Prefer Q8 for KV."}[op]
    with chat(opts, proxy) as (proc, send, read, wait):
        row["N"] = prepare(send, wait, row, lengths[key])
        if row["N"] != n:
            lengths[key] += n - row["N"]
            raise RuntimeError("wrong_snapshot_size")
        gate = None
        if load in ("idle", "tool"):
            wait("result")
            if load == "tool":
                send("/check")
                gate = stopped_check(proc.pid)
        elif load == "decode":
            while not wait("text").strip():
                pass
        elif load == "prefill":
            # Submission only. A successful fork during prefill must also
            # have the corresponding worker-side phase measurement.
            deadline = time.monotonic() + 5
            while not proxy.bodies:
                if time.monotonic() > deadline:
                    raise RuntimeError("missing_prefill_request")
                time.sleep(0.001)
        start = send(cmd)
        if gate and row["arm"]=="base":
            # The original line reader cannot handle input at the barrier.
            # Do not keep a blocked test alive for the process timeout.
            os.kill(gate, signal.SIGCONT)
            wait("result")
            raise RuntimeError("baseline_no_live_reader")
        first = None
        side = None
        progress = 0
        pending = False
        while True:
            try:
                now, kind, value = read()
            except RuntimeError as err:
                if (str(err) == "error_length" and row.get("side_done")
                        and side is not None and len(proxy.bodies) >= 2):
                    # Retokenize only after the timed trial. No next Main
                    # request was observed, so isolation remains unverified.
                    try:
                        measure_prefix(proxy.port, row, *proxy.bodies[:2], side)
                    except Exception as diagnostic:
                        row["prefix_error"] = type(diagnostic).__name__
                raise
            if kind == "live" and value["state"] == "pending":
                pending = True
                if gate and not ask:
                    os.kill(gate, signal.SIGCONT)
                    gate = None
            if kind == "side_usage":
                side = value
                row["side_cached"] = value.get("cached")
            if kind == "side_text" and value.strip() and first is None:
                first = now
                # Main can subsequently exhaust its output budget. Preserve
                # the visible latency while still failing the whole trial.
                row["ttft_ms"] = (first-start)/1e6
            if kind == "text" and value.strip():
                progress += 1
                if load == "idle" and ask and first is None:
                    first = now
            if kind == "live" and value["state"] == "side_done":
                row["side_done"] = True
                if gate:
                    os.kill(gate, signal.SIGCONT)
                    gate = None
            if kind == "usage" and not ask and pending and len(proxy.bodies) >= 2:
                side = value
            if kind == "usage" and load == "prefill" and "main_cached" not in row:
                row.update(main_cached=value.get("cached"), main_prompt_ms=value.get("prompt_ms"))
            if kind == "result":
                if load == "idle" and ask:
                    side = value.get("metrics", side)
                break
        if gate:
            raise RuntimeError("missing_barrier_ack")
        if not ask and (load in ("idle", "tool") or side is None):
            send("No tools. Reply only OK.")
            side = wait("usage")
            wait("result")
        if side is None or len(proxy.bodies) < 2:
            raise RuntimeError("missing_usage")
        row["ttft_ms"] = (first-start)/1e6 if first else None
        row["main_text_events"] = progress
        old, new = proxy.bodies[:2]
        if ask:
            send("No tools. Reply only OK.")
            row["next_main_cached"] = wait("usage")["cached"]
            wait("result")
        stats = measure_prefix(proxy.port, row, old, new, side)
        if load == "prefill" and ask:
            row["prefill_verified"] = stats.get("main_prefill") is True
        row.update(isolated=old.get("tools") == new.get("tools") and
                   old["messages"][0] == new["messages"][0] and
                   (not ask or (bool(stats) and q not in str(proxy.bodies[-1]["messages"]))))
        if ask and row["next_main_cached"] < n-2048:
            raise RuntimeError("main_prefix_lost")


@contextlib.contextmanager
def sample_memory(row, path):
    row["vram_peak"] = None
    if path is None:
        yield
        return
    stop = threading.Event()
    initial = int(path.read_text())
    row.update(vram_initial=initial, vram_peak=initial, vram_samples=1)

    def poll():
        try:
            while not stop.wait(.01):
                row["vram_peak"] = max(row["vram_peak"], int(path.read_text()))
                row["vram_samples"] += 1
        except (OSError, ValueError):
            row["vram_peak"] = None

    sampler = threading.Thread(target=poll)
    sampler.start()
    try:
        yield
    finally:
        stop.set()
        sampler.join()
        row["vram_after"] = int(path.read_text())
        if row["vram_samples"] < 2:
            row["vram_peak"] = None


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", default="target/release/crimson")
    parser.add_argument("--port", type=int)
    parser.add_argument("--arm", default="candidate", choices=["candidate", "base"])
    parser.add_argument("--backend", required=False)
    parser.add_argument("--revision", required=False)
    parser.add_argument("--timeout", type=int, default=600)
    parser.add_argument("--warm-prefill", action="store_true",
                        help="prime a 512-token shorter control before each prefill trial")
    parser.add_argument("--rewrite-tail", action="store_true",
                        help="include the previous trailing instruction in the warm control")
    parser.add_argument("--vram", type=Path, help="dedicated AMD device mem_info_vram_used")
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--matrix", action="store_true")
    group.add_argument("--run", help="exact run ID from the manifest")
    group.add_argument("--cell", help="one full size-load-operation cell including warm-ups")
    parser.add_argument("--accept", action="store_true")
    opts = parser.parse_args()
    if not opts.port:
        print("SKIP dedicated GPU port not specified", file=sys.stderr)
        return int(opts.accept)
    if not opts.backend or not opts.revision:
        parser.error("--backend and --revision are required for measurements")
    config = json.load(call(opts.port, "/v1/models"))["data"][0]["meta"]["engine"]
    if (config["seq_ctx"], config["seqs"], config["kv"], config["spec_depth"]) != (262144, 1, "q8_0", 2):
        parser.error("wrong context, seat, KV or depth")
    if opts.arm == "candidate" and not config.get("h20_side"):
        parser.error("dedicated test worker needs AMD_H20_SIDE=1")
    rows = [r for r in schedule() if r["arm"] == opts.arm]
    if opts.cell:
        rows = [r for r in rows if opts.cell == f"{r['size']}-{r['load']}-{r['op']}"]
    elif not opts.matrix:
        run = opts.run or f"4096-decode-btw-0-{opts.arm}"
        rows = [r for r in rows if r["run"] == run]
    if not rows:
        parser.error("no matching run")
    sha = hashlib.sha256(Path(opts.cli).read_bytes()).hexdigest()
    lengths = {}
    failed = False
    with ThreadingHTTPServer(("127.0.0.1", 0), Record) as proxy:
        proxy.port = opts.port
        threading.Thread(target=proxy.serve_forever, daemon=True).start()
        for row in rows:
            row.update(backend=opts.backend, model=config["profile"], revision=opts.revision,
                       cli_sha256=sha, scheduler="single" if opts.arm == "base" else "dynamic")
            try:
                with sample_memory(row, opts.vram):
                    trial(opts, proxy, row, lengths)
            except (TimeoutError, queue.Empty):
                row["error"] = "timeout"
            except Exception as exc:  # noqa: BLE001 - record every failed trial for the scorer
                row["error"] = str(exc) if isinstance(exc, RuntimeError) else type(exc).__name__
            print(json.dumps(row), flush=True)
            failed |= bool(row.get("error"))
        proxy.shutdown()
    # One arm cannot constitute acceptance. Use h20_matrix.py on paired and
    # instrumented rows including an independent driver VRAM measurement.
    return int(failed or opts.accept)


if __name__ == "__main__":
    sys.exit(main())
