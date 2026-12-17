"""Live CLI demonstration with real generation. Only synthetic prompts and workspace."""
import argparse
from http.server import ThreadingHTTPServer
import json
import threading

from h20_gpu import Record, chat


def demo(opts, proxy):
    with chat(opts, proxy) as (_, send, read, wait):
        def log(kind, **fields):
            print(json.dumps(dict(seq=read.seq, kind=kind, **fields), ensure_ascii=False), flush=True)

        def until(state, start):
            answer = []
            first = None
            stats = {}
            while True:
                now, kind, v = read()
                if kind == "side_usage":
                    stats = v["h20"]
                if kind == "side_text":
                    answer.append(v)
                    if first is None and v.strip():
                        first = (now-start)/1e6
                if kind == "live":
                    log(v["state"], message=v["id"], text=v["text"], ms=(now-start)/1e6)
                    if v["state"] == state:
                        return "".join(answer), first, stats
                if kind == "result":
                    raise RuntimeError("job ended before " + state)

        send("Respond directly in plain text without tools. Write a 350-word beginner's"
             " tutorial about Vulkan command buffers. Begin now.")
        while not wait("text").strip():
            pass
        log("main_visible")
        until("status", send("Wie weit bist du?"))
        assert len(proxy.bodies) == 1
        questions = ["Warum verwendet Vulkan Command Buffers? Antworte in einem Satz.",
                     "Was wäre die Alternative? Ein kurzer Satz."]
        for q in questions:
            answer, ttft, stats = until("side_done", send(q))
            log("answer", question=q, answer=answer, ttft_ms=ttft, **stats)
            assert answer.strip() and ttft and stats["main_end"] > stats["main_start"]
        correction = "Correction: stop the tutorial and reply with just VIOLET. No tools."
        follow = "Respond only with JADE. No tools."
        send(correction)
        send("/queue " + follow)
        applied, replies, queued = False, [], []
        while True:
            _, kind, data = read()
            if kind == "live":
                log(data["state"], message=data["id"], text=data["text"])
                applied |= data["state"] == "applied"
                if data["state"] == "started":
                    queued.append(read.seq)
            if kind == "request" and applied:
                replies.append([])
            if kind == "text" and replies:
                replies[-1].append(data)
            if kind == "result":
                break
        texts = ["".join(r).strip() for r in replies]
        main = [b["messages"] for b in proxy.bodies if "h20_side" not in b]
        side = [b["messages"] for b in proxy.bodies if "h20_side" in b]
        assert len(main) == 3 and len(side) == 2 and questions[0] in str(side[1])
        assert not any(q in str(main) for q in questions)
        assert correction in main[1][-1]["content"] and follow in main[2][-1]["content"]
        assert len(queued) == 1 and applied
        log("result", replies=texts, main_calls=len(main), side_calls=len(side),
            queued_starts=queued, isolated=True)
        assert texts == ["VIOLET", "JADE"]


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--cli", default="target/release/amd-engine")
    parser.add_argument("--timeout", type=int, default=120)
    opts = parser.parse_args()
    with ThreadingHTTPServer(("127.0.0.1", 0), Record) as proxy:
        proxy.port = opts.port
        threading.Thread(target=proxy.serve_forever, daemon=True).start()
        try:
            demo(opts, proxy)
        finally:
            proxy.shutdown()
