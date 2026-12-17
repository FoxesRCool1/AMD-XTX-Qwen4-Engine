"""Ask about an unfinished sandbox test, then follow up after GPU lease release."""

import argparse
import json
import os
import signal
import threading
from http.server import ThreadingHTTPServer
from pathlib import Path

from h20_gpu import Record, chat, stopped_check
from h20_stress import released


def check(opts, proxy):
    with chat(opts, proxy) as (proc, send, read, wait), opts.log.open() as log:
        send("We use Vulkan for rendering. No tools. Reply only OK.")
        wait("result")
        log.seek(0, 2)
        send("/check")
        gate = stopped_check(proc.pid)
        try:
            questions = [
                "Has the test currently running already passed? Answer in one short sentence.",
                "Give its status in one word. Choose PASS, FAIL or PENDING.",
            ]
            replies = []
            for question in questions:
                send("/btw " + question)
                chunks = []
                while True:
                    _, kind, data = read()
                    assert kind not in ("result", "tool_start")
                    if kind == "side_text":
                        chunks.append(data)
                    if kind == "live" and data["state"] == "side_done":
                        break
                assert stopped_check(proc.pid) == gate
                row = released(log)
                assert not row["cancelled"] and row["released_pages"] > 0
                assert all(
                    row[k + "_before"] == row[k + "_after"]
                    for k in ("device", "buffers")
                )
                reply = "".join(chunks).strip()
                assert reply
                replies.append(reply)
                print(
                    json.dumps({"check_stopped": True, "reply": reply, **row}),
                    flush=True,
                )
            main, first, second = proxy.bodies
            assert "h20_side" not in main and first["h20_side"] == second["h20_side"]
            history = second["messages"][-1]["content"]
            assert (
                questions[0] in history
                and json.dumps(replies[0], ensure_ascii=False)[1:-1] in history
            )
        finally:
            os.kill(gate, signal.SIGCONT)
        wait("result")
        print(
            json.dumps({"history": True, "check_resumed": True, "status": replies[-1]})
        )
        assert replies[-1] == "PENDING"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", default="target/release/crimson")
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--log", type=Path, required=True)
    parser.add_argument("--timeout", type=int, default=120)
    args = parser.parse_args()
    with ThreadingHTTPServer(("127.0.0.1", 0), Record) as server:
        server.port = args.port
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            check(args, server)
        finally:
            server.shutdown()
