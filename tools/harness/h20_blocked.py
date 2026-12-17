"""Use a real isolated test process, side generation and a subsequent file read."""
import argparse
from http.server import ThreadingHTTPServer
import json
import os
import signal
import threading

from h20_gpu import Record, chat, stopped_check


def demo(opts, proxy):
    with chat(opts, proxy, read_demo=True) as (proc, send, read, wait):
        def log(kind, **fields):
            print(json.dumps(dict(seq=read.seq, kind=kind, **fields)), flush=True)

        def live(state):
            while True:
                v = wait("live")
                if v["state"] == state:
                    log(state, job=v["job"], message=v["id"])
                    return v

        send("We use Vulkan for rendering. No tools. Reply only OK.")
        wait("result")
        send("/check")
        gate = stopped_check(proc.pid)
        try:
            job = live("started")["job"]
            send("Wie weit bist du?")
            assert live("status")["job"] == job and len(proxy.bodies) == 1
            question = "Was wäre die Alternative zu Vulkan? Antworte in einem Satz."
            start = send(question)
            answer, first = [], None
            while True:
                now, kind, v = read()
                assert kind not in ("result", "tool_start")
                if kind == "side_text" and v.strip():
                    if first is None:
                        first = (now-start)/1e6
                        log("side_visible", ms=first)
                    answer.append(v)
                if kind == "live" and v["state"] == "side_done":
                    assert v["job"] == job and answer
                    log("side_done", message=v["id"], text="".join(answer))
                    break
            assert len(proxy.bodies) == 2 and proxy.bodies[1].get("h20_side")
            send("/steer Read correct.txt now using read_range. Report only the word in it.")
            change = live("pending")
            send("/queue No tools. Reply only JADE.")
            follow = live("pending")
            assert change["job"] == follow["job"] == job and stopped_check(proc.pid) == gate
            log("release", blocked=True)
        finally:
            os.kill(gate, signal.SIGCONT)
        starts, tools, output = [], [], {}
        current = None
        while True:
            _, kind, data = read()
            if kind == "live":
                assert data["job"] == job
                if data["state"] == "started":
                    current = data["id"]
                    starts.append(current)
                    output[current] = []
                log(data["state"], job=job, message=data["id"])
            if kind == "tool_start":
                tools.append(data["name"])
                log(kind, name=data["name"])
            if kind == "tool_end":
                assert "AMETHYST" in str(data["output"])
                log(kind, confirmed=True)
            if kind == "text" and current is not None:
                output[current].append(data)
            if kind == "result":
                break
        replies = ["".join(output[i]).strip() for i in starts]
        log("result", starts=starts, tools=tools, replies=replies, calls=len(proxy.bodies))
        assert starts == [change["id"], follow["id"]] and tools == ["read_range"]
        assert replies == ["AMETHYST", "JADE"]
        mains = [b["messages"] for b in proxy.bodies if "h20_side" not in b]
        assert len(mains) == 4 and question not in str(mains)
        action, = mains[2][-2]["tool_calls"]
        args = action["function"]["arguments"]
        assert (json.loads(args) if isinstance(args, str) else args)["path"] == "correct.txt"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", default="target/release/amd-engine")
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--timeout", type=int, default=120)
    opts = parser.parse_args()
    with ThreadingHTTPServer(("127.0.0.1", 0), Record) as proxy:
        proxy.port = opts.port
        threading.Thread(target=proxy.serve_forever, daemon=True).start()
        try:
            demo(opts, proxy)
        finally:
            proxy.shutdown()
