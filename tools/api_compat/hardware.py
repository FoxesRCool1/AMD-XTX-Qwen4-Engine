"""Short probes for an already admitted, private, local XTX test server.

The caller owns the server lifecycle, GPU lock and device error monitor.
No tools are executed. This module never starts a model.
"""

import argparse
import concurrent.futures
import http.client
import json
import threading
import time
from contextlib import closing
from pathlib import Path

from cases import GIF, STOP
from device_checks import check, stable
from wire import chat, messages, require


class Acceptance:
    def __init__(self, port, out, before=lambda: None):
        self.port = port
        self.out = out
        self.before = before
        self.ids = set()
        self.lock = threading.Lock()
        self.pairs = {}

    def save(self, name, record):
        (self.out / (name + ".json")).write_text(
            json.dumps(record, ensure_ascii=False, indent=2) + "\n"
        )

    def get(self, path):
        self.before()
        with closing(
            http.client.HTTPConnection("127.0.0.1", self.port, timeout=10)
        ) as conn:
            conn.request("GET", path)
            r = conn.getresponse()
            require(r.status == 200, path, r.status)
            if path == "/metrics":
                return {
                    k: float(v)
                    for line in r.read().decode().splitlines()
                    if line and not line.startswith("#")
                    for k, v in [line.split()]
                }
            return json.loads(r.read())

    def request(
        self, name, api, stream, prompt, limit=64, thinking=False, abort=None, **extra
    ):
        self.before()
        is_chat = api == "chat"
        path = "/v1/chat/completions" if is_chat else "/v1/messages"
        req = {
            "model": "amd-engine",
            "messages": [{"role": "user", "content": prompt}],
            "temperature": 0,
            "seed": 1,
            "stream": stream,
            "max_tokens": limit,
            "cache_prompt": False,
            "reasoning_effort": "high" if thinking else "off",
            "crimson_options": {
                "include_context": True,
                "include_reasoning_usage": True,
                "include_cache_details": True,
                "include_timings": True,
                "include_progress": stream,
            },
            **extra,
        }
        if is_chat and stream:
            req["stream_options"] = {"include_usage": True}
        with closing(
            http.client.HTTPConnection("127.0.0.1", self.port, timeout=90)
        ) as conn:
            conn.request(
                "POST", path, json.dumps(req), {"Content-Type": "application/json"}
            )
            with conn.getresponse() as r:
                rid = r.headers["x-request-id"]
                with self.lock:
                    require(rid and rid not in self.ids, "request ID", rid)
                    self.ids.add(rid)
                require(
                    r.status == 200,
                    name,
                    r.status,
                    r.read()[:512] if r.status != 200 else "",
                )
                if abort is not None:
                    lines = []
                    for line in r:
                        lines.append(line.decode())
                        if abort.is_set():
                            self.save(
                                name,
                                {
                                    "request_id": rid,
                                    "body": req,
                                    "partial": lines,
                                    "cancelled": True,
                                },
                            )
                            return None
                    raise ValueError("stream ended before cancellation")
                raw = r.read().decode()
        self.save(name, {"request_id": rid, "body": req, "raw": raw})
        response = (chat if is_chat else messages)(raw, stream)
        check(response, name, req, rid, self.ctx, is_chat, thinking)
        with self.lock:
            for key in [response["id"], *(c[0] for c in response["calls"])]:
                require(
                    key and key not in self.ids, "duplicate response or tool ID", key
                )
                self.ids.add(key)
            if "-json-" in name:
                self.pairs[name] = stable(response)
            elif "-sse-" in name:
                first = self.pairs.pop(name.replace("-sse-", "-json-"))
                require(first == stable(response), "JSON/SSE mismatch", name)
        return response

    def tools(self, api, stream, tag):
        is_chat = api == "chat"
        prompt = "Check the record using lookup. If the tool failed, reply FAILED. Otherwise reply OK."
        schema = {"type": "object", "properties": {}}
        tool = (
            {"type": "function", "function": {"name": "lookup", "parameters": schema}}
            if is_chat
            else {"name": "lookup", "input_schema": schema}
        )
        choice = (
            {"type": "function", "function": {"name": "lookup"}}
            if is_chat
            else {"type": "tool", "name": "lookup", "disable_parallel_tool_use": True}
        )
        first = self.request(
            tag + "-call", api, stream, prompt, tools=[tool], tool_choice=choice
        )
        require(
            len(first["calls"]) == 1
            and first["reason"] == ("tool_calls" if is_chat else "tool_use"),
            first,
        )
        key, name, args = first["calls"][0]
        require(
            key and name == "lookup" and isinstance(args, dict), "invalid tool", first
        )
        history = [{"role": "user", "content": prompt}]
        if is_chat:
            history.extend(
                [
                    {
                        "role": "assistant",
                        "content": None,
                        "tool_calls": [
                            {
                                "id": key,
                                "type": "function",
                                "function": {
                                    "name": name,
                                    "arguments": json.dumps(args),
                                },
                            }
                        ],
                    },
                    {
                        "role": "tool",
                        "tool_call_id": key,
                        "content": "[tool_error]\nrecord unavailable",
                    },
                ]
            )
        else:
            history.extend(
                [
                    {
                        "role": "assistant",
                        "content": [
                            {"type": "tool_use", "id": key, "name": name, "input": args}
                        ],
                    },
                    {
                        "role": "user",
                        "content": [
                            {
                                "type": "tool_result",
                                "tool_use_id": key,
                                "is_error": True,
                                "content": "record unavailable",
                            }
                        ],
                    },
                ]
            )
        reply = self.request(
            tag + "-result",
            api,
            stream,
            prompt,
            messages=history,
            tools=[tool],
            tool_choice="none" if is_chat else {"type": "none"},
        )
        require(
            not reply["calls"] and "FAILED" in reply["text"].upper(),
            "tool follow-up",
            reply["text"],
        )

    def text(self):
        for api in ("chat", "messages"):
            for stream in (False, True):
                tag = api + ("-sse" if stream else "-json")
                end = self.request(
                    tag + "-stop",
                    api,
                    stream,
                    "Output exactly the following string and nothing else: okEND_OF_TASKrest",
                    **{"stop" if api == "chat" else "stop_sequences": [STOP]},
                )
                require(
                    end["text"] == "ok"
                    and end["reason"] == ("stop" if api == "chat" else "stop_sequence"),
                    end,
                )
                require(end["sequence"] == (None if api == "chat" else STOP), end)
                self.request(
                    tag + "-thinking",
                    api,
                    stream,
                    "What is 17 plus 25?",
                    limit=96,
                    thinking=True,
                    thinking_budget_tokens=48,
                )
                self.tools(api, stream, tag)
            prefix = "".join(
                f"Row {i:03d} records a synthetic count of {i + 17} units.\n"
                for i in range(160)
            )
            self.request(
                api + "-prime",
                api,
                False,
                prefix + "Give the first count.",
                16,
                cache_prompt=True,
            )
            warm = self.request(
                api + "-warm",
                api,
                True,
                prefix + "Give the final count.",
                16,
                cache_prompt=True,
            )
            require(warm["crimson"]["cache"]["cached_tokens"] > 0, "no real cache hit")
        require(not self.pairs, "missing paired request")
        self.overlap()

    def overlap(self):
        initial = self.get("/metrics")
        abort = threading.Event()

        def run(label, api, cancel):
            prompt = f"Print 500 lines numbered 1 to 500, each prefixed with {label}. No explanation or code."
            return self.request(
                label, api, True, prompt, 512, abort=cancel, cache_prompt=True
            )

        with concurrent.futures.ThreadPoolExecutor(2) as pool:
            a = pool.submit(run, "ALPHA", "chat", None)
            b = pool.submit(run, "BRAVO", "messages", abort)
            deadline = time.monotonic() + 15
            while True:
                slots = self.get("/slots")
                active = [
                    s
                    for s in slots
                    if s["is_processing"] and s["next_token"][0]["n_decoded"] >= 20
                ]
                if len(active) == 2:
                    require(active[0]["id_task"] != active[1]["id_task"], active)
                    self.save("overlap", slots)
                    break
                require(
                    time.monotonic() < deadline and not a.done() and not b.done(),
                    "no overlap",
                )
                time.sleep(0.015)
            abort.set()
            require(b.result() is None, "cancel")
            result = a.result()
            require(
                "ALPHA" in result["text"] and "BRAVO" not in result["text"],
                "mixed response",
            )
            require(result["timings"]["pair_rounds"] > 0, "no paired decode")
            health = self.get("/health")
            final = self.get("/metrics")
            self.save(
                "cancel-proof",
                {"before": initial, "after": final, "pending": health["pending"]},
            )
            require(health["pending"] == 0, "pending requests")
            for key, delta in [
                ("requests_total", 2),
                ("request_failures_total", 0),
                ("requests_disconnected_total", 1),
            ]:
                k = "amd_engine_" + key
                require(final[k] - initial[k] == delta, k, initial[k], final[k])

    def image(self):
        for api in ("chat", "messages"):
            part = (
                {
                    "type": "image_url",
                    "image_url": {"url": "data:image/gif;base64," + GIF},
                }
                if api == "chat"
                else {
                    "type": "image",
                    "source": {
                        "type": "base64",
                        "media_type": "image/gif",
                        "data": GIF,
                    },
                }
            )
            reply = self.request(
                api + "-image",
                api,
                api == "messages",
                [part, {"type": "text", "text": "Name the dominant colour."}],
                32,
            )
            require(
                reply["crimson"]["cache"]["image_tokens"] > 0
                and reply["crimson"]["timings"]["image_encoded_n"] > 0
                and reply["text"],
                "image",
                reply,
            )

    def run(self, mode):
        meta = self.get("/v1/models")["data"][0]["meta"]
        self.ctx = meta["n_ctx"]
        require(
            meta["engine"]["capabilities"]["context_details"], "missing capabilities"
        )
        if mode == "text":
            require(meta["engine"]["seqs"] == 2, "two seats required")
            self.text()
        elif mode == "image":
            self.image()
        else:
            raise ValueError(mode)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--mode", choices=("text", "image"), required=True)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=False)
    Acceptance(args.port, args.out).run(args.mode)
