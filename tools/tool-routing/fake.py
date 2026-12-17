"""A scripted OpenAI endpoint on loopback. Records the exact requests the agent sends."""

import json
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


class Endpoint:
    """`reply(request)` returns a message dict, or a list of raw SSE lines."""

    def __init__(self, reply, window=262144, engine=None):
        self.requests, self.lock = [], threading.Lock()
        outer = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def send(self, value):
                body = json.dumps(value).encode()
                self.send_response(200)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def do_GET(self):
                # R0 addresses this worker with the engine alias, irrespective of its display ID.
                config = {"seq_ctx": window, "seqs": 1, "mmproj": False,
                          "chat_model": "amd-engine", **(engine or {})}
                self.send({"data": [{"id": "test", "meta": {"chat_protocol": "amd-engine-chat-v1", "engine": config}}]})

            def do_POST(self):
                body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                if self.path == "/apply-template":
                    tools = json.dumps(body.get("tools", []), ensure_ascii=False)
                    return self.send({"prompt": tools + json.dumps(body["messages"])})
                if self.path == "/tokenize":
                    return self.send({"tokens": list(body["content"].encode())[::4]})
                if self.path != "/v1/chat/completions":
                    return self.send_error(404)
                with outer.lock:
                    outer.requests.append(body)
                answer = reply(body)
                if isinstance(answer, list):
                    self.send_response(200)
                    self.end_headers()
                    for line in answer:
                        self.wfile.write(line.encode() + b"\n")
                    return None
                calls = answer.get("tool_calls")
                stream = body.get("stream") is True
                if stream and calls:
                    answer = {"tool_calls": [{"index": i, **c} for i, c in enumerate(calls)]}
                value = {"choices": [{"index": 0, "delta" if stream else "message": answer,
                                      "finish_reason": "tool_calls" if calls else "stop"}],
                         "usage": {"completion_tokens": 1},
                         "timings": dict.fromkeys(("prompt_n", "cache_n", "prompt_ms", "predicted_ms"), 0)}
                if not stream:
                    return self.send(value)
                self.send_response(200)
                self.end_headers()
                self.wfile.write(f"data: {json.dumps(value)}\n\ndata: [DONE]\n\n".encode())
                return None

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.port = str(self.server.server_port)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def close(self):
        self.server.shutdown()
        self.server.server_close()


def call(name, args, key="c1"):
    return {"id": key, "type": "function",
            "function": {"name": name, "arguments": json.dumps(args, ensure_ascii=False)}}


def names(request):
    return [t["function"]["name"] for t in request.get("tools", [])]


def last_result(request):
    """The newest tool result of this turn as JSON, or None."""
    last = request["messages"][-1]
    return json.loads(last["content"]) if last["role"] == "tool" else None


class Ideal:
    """Wants one tool per user message and takes the shortest path the request allows."""

    def __init__(self, plan):
        self.plan, self.count = plan, 0

    def __call__(self, request):
        turn = max(i for i, m in enumerate(request["messages"]) if m["role"] == "user")
        text = request["messages"][turn]["content"]
        wish = next((w for key, w in self.plan.items() if key in text), None)
        self.count += 1
        key = f"call{self.count}"
        if wish is None:
            return {"content": "Done."}
        alias, args, query = wish
        done = [m for m in request["messages"][turn + 1:] if m["role"] == "assistant"
                and any(c["function"]["name"] in (alias, "invoke_tool")
                        for c in m.get("tool_calls", []))]
        if done:
            return {"content": "Answer from the result."}
        if alias in names(request):
            return {"tool_calls": [call(alias, args, key)]}
        result = last_result(request)
        for found in (result or {}).get("tools", []):
            if found["name"] == alias and "handle" in found:
                return {"tool_calls": [call("invoke_tool", {"handle": found["handle"],
                                                            "arguments": args}, key)]}
        if result is None and "tool_search" in names(request):
            return {"tool_calls": [call("tool_search", {"query": query}, key)]}
        return {"content": "That capability is missing."}
