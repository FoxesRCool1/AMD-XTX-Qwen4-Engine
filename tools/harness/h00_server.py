"""Scripted loopback server for todo/2026-12-16-h00.md (steps 03 and 04). No model, no GPU.

`server(replies, seen)` answers chat requests in order from `replies` and sends its stream in seven-byte
pieces (`http.piece`). A reply is text, a list of tool calls, a function of the request or a (reply, finish reason) pair.
`seen` collects the chat requests. `http.log` lists every request with time, method and path, so a test can
count repeats without asking the program under test.

Failures take the place of a reply. Set as `http.always` they apply to every path, /v1/models included:

  Fail      an error as the real server words it: QUEUE_FULL, ASLEEP, STOPPED, NOT_LOADED
  Cut       sends the first `after` bytes of the body, then closes or resets the connection
  Hold      sends the first `after` bytes, sets `entered` and waits for `release`. `closed` is set when the
            client has gone. With `after=None` not even the status line is sent before the release

`http.health` is the body of /health. `server(..., listen=False)` reserves a port where connections are
refused until `http.listen()`.
"""

import dataclasses
import json
import select
import socket
import struct
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


@dataclasses.dataclass
class Fail:
    status: int
    kind: str
    message: str
    headers: dict = dataclasses.field(default_factory=dict)


# Status, type, text and header as in crates/server/src/api.rs and api/health.rs.
QUEUE_FULL = Fail(503, "unavailable_error", "request queue full", {"Retry-After": "1"})
ASLEEP = Fail(503, "engine_asleep", "engine_asleep: POST /resume to enable inference")
STOPPED = Fail(503, "unavailable_error", "the engine has stopped")
NOT_LOADED = Fail(
    503,
    "unavailable_error",
    "cannot load: heap Device: need 17.000 GiB, only 3.000 GiB free in the budget",
)


@dataclasses.dataclass
class Cut:
    reply: object
    after: int
    reset: bool = False


@dataclasses.dataclass
class Hold:
    reply: object = "Released."
    after: int | None = None
    entered: threading.Event = dataclasses.field(default_factory=threading.Event)
    release: threading.Event = dataclasses.field(default_factory=threading.Event)
    closed: threading.Event = dataclasses.field(default_factory=threading.Event)


def prompt(request):
    return json.dumps(request["messages"])


def count(text):
    """The fixture tokenizer: one token per four bytes."""
    return list(text.encode()[::4])


def usage(request, render=prompt):
    # The agent refuses a turn whose prompt length differs from its own count.
    n = len(count(render(request)))
    return {"prompt_tokens": n, "completion_tokens": 20, "total_tokens": n + 20}


def frames(reply, finish, used):
    """Server-sent events. Two calls arrive interleaved, argument piece by argument piece."""

    def event(delta, reason=None):
        data = {"choices": [{"index": 0, "delta": delta, "finish_reason": reason}]}
        return b"data: " + json.dumps(data, ensure_ascii=False).encode() + b"\n\n"

    if isinstance(reply, str):
        body = b"".join(
            event({"content": reply[i : i + 9]}) for i in range(0, len(reply), 9)
        )
    else:
        body = b"".join(
            event(
                {
                    "tool_calls": [
                        {
                            "index": i,
                            "id": c["id"],
                            "function": {"name": c["name"], "arguments": ""},
                        }
                    ]
                }
            )
            for i, c in enumerate(reply)
        )
        for at in range(0, max(len(c["arguments"]) for c in reply), 5):
            for i, c in enumerate(reply):
                if piece := c["arguments"][at : at + 5]:
                    body += event(
                        {"tool_calls": [{"index": i, "function": {"arguments": piece}}]}
                    )
    last = {"choices": [], "usage": used}
    return (
        body
        + event({}, finish)
        + b"data: "
        + json.dumps(last).encode()
        + b"\n\ndata: [DONE]\n\n"
    )


def whole(reply, finish, used):
    calls = (
        []
        if isinstance(reply, str)
        else [
            {
                "id": c["id"],
                "type": "function",
                "function": {k: c[k] for k in ("name", "arguments")},
            }
            for c in reply
        ]
    )
    message = {
        "role": "assistant",
        "content": reply if isinstance(reply, str) else None,
        "tool_calls": calls,
    }
    return json.dumps(
        {"choices": [{"message": message, "finish_reason": finish}], "usage": used}
    ).encode()


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def send(self, body, kind="application/json", fault=None, status=200, headers=()):
        stop = None if fault is None else fault.after
        if isinstance(fault, Hold) and stop is None:
            self.hold(fault)
        self.send_response(status)
        self.send_header("Content-Type", kind)
        for name, value in headers:
            self.send_header(name, value)
        self.end_headers()
        size = self.server.piece if kind.startswith("text") else len(body)
        first = len(body) if stop is None else min(stop, len(body))
        for low, high in ((0, first), (first, len(body))):
            for at in range(low, high, size):
                self.wfile.write(body[at : min(at + size, high)])
                self.wfile.flush()
            if low == 0 and isinstance(fault, Cut):
                if fault.reset:
                    linger = struct.pack("ii", 1, 0)
                    self.connection.setsockopt(
                        socket.SOL_SOCKET, socket.SO_LINGER, linger
                    )
                    socket.close(self.connection.detach())
                return
            if low == 0 and isinstance(fault, Hold) and stop is not None:
                self.hold(fault)

    def hold(self, fault):
        fault.entered.set()
        while not fault.release.wait(0.01):
            # A readable socket without data means that the client closed it.
            if select.select([self.connection], [], [], 0)[0]:
                fault.closed.set()
                raise ConnectionResetError

    def fail(self, fault):
        error = {"code": fault.status, "message": fault.message, "type": fault.kind}
        self.send(
            json.dumps({"error": error}).encode(),
            status=fault.status,
            headers=fault.headers.items(),
        )

    def handle_one_request(self):
        try:
            super().handle_one_request()
        except (BrokenPipeError, ConnectionResetError):
            self.close_connection = True

    def do_GET(self):
        self.route(None)

    def do_POST(self):
        self.route(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))

    def route(self, request):
        http = self.server
        http.log.append((time.monotonic(), self.command, self.path))
        fault = http.always
        if isinstance(fault, Fail):
            return self.fail(fault)
        if self.path == "/health":
            stopped = http.health.get("status") == "stopped"
            body = json.dumps(http.health).encode()
            return self.send(body, fault=fault, status=503 if stopped else 200)
        if request is None:
            engine = {"chat_model": "amd-engine", "seq_ctx": 32768, "ctx": 32768, "seqs": 1, "kv": "q8_0"}
            models = {"data": [{"id": "fixture", "meta": {"chat_protocol": "amd-engine-chat-v1", "engine": engine}}]}
            return self.send(json.dumps(models).encode(), fault=fault)
        if self.path == "/mcp":
            method = request["method"]
            http.mcp_methods.append(method)
            if method == "notifications/initialized":
                self.send_response(202)
                self.end_headers()
                return
            if method == "initialize":
                result = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}}
            elif method == "tools/list":
                schema = {"type": "object", "properties": {}}
                result = {"tools": [{"name": "look", "inputSchema": schema}]}
            else:
                return self.send_error(403)
            message = {"jsonrpc": "2.0", "id": request["id"], "result": result}
            return self.send(json.dumps(message).encode())
        if self.path == "/apply-template":
            body = {"prompt": http.render(request)}
            return self.send(json.dumps(body).encode(), fault=fault)
        if self.path == "/tokenize":
            body = {"tokens": count(request["content"])}
            return self.send(json.dumps(body).encode(), fault=fault)
        with http.lock:
            number = len(http.seen)
            http.seen.append(request)
        replies = http.replies
        reply = replies[number] if number < len(replies) else "The script has ended."
        if isinstance(reply, Fail):
            return self.fail(reply)
        if isinstance(reply, (Cut, Hold)):
            fault, reply = reply, reply.reply
        finish = None
        if isinstance(reply, tuple):
            reply, finish = reply
        if callable(reply):
            reply = reply(request)
        if isinstance(reply, list):
            reply = [{"id": f"call-{number}-{i}", **c} for i, c in enumerate(reply)]
        finish = finish or ("stop" if isinstance(reply, str) else "tool_calls")
        stream = request.get("stream")
        body = (frames if stream else whole)(reply, finish, usage(request, http.render))
        kind = "text/event-stream" if stream else "application/json"
        self.send(body, kind, fault)


class Server(ThreadingHTTPServer):
    def __init__(self, replies, seen, port, render=prompt):
        super().__init__(("127.0.0.1", port), Handler, bind_and_activate=False)
        self.mcp_methods = []
        self.render = render
        self.replies, self.seen, self.log = replies, seen, []
        self.always, self.lock, self.piece = None, threading.Lock(), 7
        self.health = {"status": "ok", "loaded": True, "pending": 0}
        self.server_bind()

    def listen(self):
        self.server_activate()
        threading.Thread(target=self.serve_forever, daemon=True).start()


def server(replies, seen, port=0, listen=True, *, render=prompt):
    http = Server(replies, seen, port, render)
    if listen:
        http.listen()
    return http
