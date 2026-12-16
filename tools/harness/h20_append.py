"""Time durable APPEND acknowledgements separately from follow-up execution."""
import argparse
from http.server import ThreadingHTTPServer
import json
import os
import signal
import threading

from h20_gpu import Record, chat, prepare, stopped_check


def measure(opts, proxy, size, load, count):
    row = dict(op="append", load=load)
    with chat(opts, proxy, calibrating=True) as (_, send, _, wait):
        length = prepare(send, wait, row, 12)
        wait("result")
    with chat(opts, proxy) as (proc, send, read, wait):
        n = prepare(send, wait, row, size - length + 12)
        assert n == size, (n, size)
        gate = None
        if load == "tool":
            wait("result")
            send("/check")
            gate = stopped_check(proc.pid)
        else:
            while not wait("text").strip():
                pass

        def ack(text, state):
            start = send(text)
            while True:
                now, kind, value = read()
                if kind == "live" and value["state"] == state:
                    return value, (now-start)/1e6
                if kind in ("error", "result", "side_usage", "request", "usage"):
                    raise RuntimeError("job advanced during acknowledgement: " + kind)

        try:
            base_calls = len(proxy.bodies)
            assert base_calls == 1
            for i in range(count):
                status, status_ms = ack("/status", "status")
                step = i + 1
                action, ack_ms = ack(f"/append Trial {step}. No tools. Reply only OK.", "pending")
                assert action["text"] == f"Append step {step} saved"
                plan = json.loads(ack("/live-plan", "plan")[0]["text"])
                saved = plan["steps"][step]
                assert saved["after"] == [0] and saved["state"] == "pending"
                assert saved["message"] == action["id"] and plan["job"] == status["job"]
                calls = proxy.bodies[base_calls:]
                print(json.dumps(dict(size=n, load=load, sample=i, revision=opts.revision,
                                      job=plan["job"], message=action["id"], step=step,
                                      ack_ms=ack_ms, status_ms=status_ms, calls=len(calls),
                                      forks=sum("h20_side" in b for b in calls),
                                      old_tokens=0 if not calls else None)), flush=True)
                assert not calls
                # Only the last accepted follow-up should run.
                if i+1 < count:
                    ack(f"/withdraw {step}", "cancelled")
        finally:
            if gate:
                os.kill(gate, signal.SIGCONT)
        started = []
        while True:
            _, kind, data = read()
            if kind == "live" and data["state"] == "started":
                started.append(data["id"])
            if kind == "result":
                break
        assert started == [action["id"]], started
        assert len(proxy.bodies) == base_calls+1 and "h20_side" not in proxy.bodies[-1]
        assert f"Trial {count}." in proxy.bodies[-1]["messages"][-1]["content"]
        print(json.dumps(dict(size=n, load=load, executed=started, subsequent_calls=1)), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", default="target/release/amd-engine")
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--revision", required=True)
    parser.add_argument("--timeout", type=int, default=300)
    parser.add_argument("--count", type=int, default=30)
    parser.add_argument("--sizes", nargs="+", type=int, default=[4096, 32768, 131072])
    parser.add_argument("--loads", nargs="+", choices=["decode", "tool"], default=["decode", "tool"])
    args = parser.parse_args()
    if not 1 <= args.count < 256:
        parser.error("count must be 1..255")
    with ThreadingHTTPServer(("127.0.0.1", 0), Record) as proxy:
        proxy.port = args.port
        threading.Thread(target=proxy.serve_forever, daemon=True).start()
        try:
            for n in args.sizes:
                for load in args.loads:
                    measure(args, proxy, n, load, args.count)
        finally:
            proxy.shutdown()
