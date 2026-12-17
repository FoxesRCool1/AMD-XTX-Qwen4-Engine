"""Both transports use real local JSON-RPC servers. Run on a Bubblewrap-capable Linux host."""
import json
import os
import signal
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from terminal import BIN

# Single-line source is also the argument of a sandboxed Python interpreter.
SERVER = r'''
import sys,json,time
count=0
cancelled=0
def serve(req):
    global count,cancelled
    method=req["method"]
    if method=="notifications/cancelled":
        cancelled+=1
        return
    if "id" not in req:
        return
    if method=="initialize":
        data={"protocolVersion":"2025-06-18","capabilities":{"tools":{}}}
    elif method=="tools/list":
        count+=1
        data={"tools":[{"name":"test"+str(i),"inputSchema":{"type":"object","properties":{}}}
                      for i in range(100 if count==1 else 99)]}
    elif method=="tools/call":
        args=req["params"]["arguments"]
        if args.get("wait"):
            return
        if args.get("crash"):
            sys.exit(1)
        if args.get("rpc"):
            return {"jsonrpc":"2.0","id":req["id"],"error":{"code":-32000,"message":"disk-full"}}
        text="x"*9000 if args.get("large") else "done "+str(cancelled)
        text=args.get("failure",text)
        data={"isError":"failure" in args,"content":[{"type":"text","text":text}]}
    return {"jsonrpc":"2.0","id":req["id"],"result":data}
'''
LOOP = '''
for line in sys.stdin:
    v=serve(json.loads(line))
    if v:
        print(json.dumps(v),flush=True)
'''
scope = {}
exec(SERVER, scope)


class Endpoint(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        msg = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert "text/event-stream" in self.headers["accept"]
        if msg["method"] != "initialize":
            assert self.headers["Mcp-Session-Id"] == "local-session"
        result = scope["serve"](msg)
        if not result and "id" in msg:
            time.sleep(2)
            return
        self.send_response(200 if result else 202)
        sse = msg["method"] == "tools/call"
        self.send_header("Content-Type", "text/event-stream" if sse else "application/json")
        self.send_header("Mcp-Session-Id", "local-session")
        self.end_headers()
        if result:
            data = json.dumps(result)
            self.wfile.write((f"data: {data}\n\n" if sse else data).encode())


class Engine(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def send(self, data):
        payload = json.dumps(data).encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def do_GET(self):
        if getattr(self.server, "fail_refresh", False):
            self.server.fail_refresh = False
            self.send_error(503)
            return
        config = {"seq_ctx": 131072, "seqs": 1}
        if self.server.preview:
            config["amd_preview"] = True
        self.send({"data": [{"id": "test", "meta": {"chat_protocol": "amd-engine-chat-v1", "engine": config}}]})

    def do_POST(self):
        req = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.path == "/apply-template":
            response = {"prompt": json.dumps(req)}
            if req.get("amd_preview"):
                assert self.server.preview
                if self.server.preview != "missing":
                    response["amd_preview"] = {
                        "effort": req.get("reasoning_effort"),
                        "output": req["max_tokens"],
                        "capacity": 131072 if self.server.preview == "match" else 65536,
                    }
            return self.send(response)
        if self.path == "/tokenize":
            return self.send({"tokens": list(req["content"].encode())})
        assert self.path == "/v1/chat/completions"
        self.server.calls.append(req)
        msg, finish = {"content": "OK"}, "stop"
        last = req["messages"][-1]
        if last["content"].endswith("request settings"):
            msg = {"tool_calls": [{"id": "plan", "function": {
                "name": "engine_plan", "arguments": json.dumps({"settings": "effort=low"})}}]}
            finish = "tool_calls"
        elif last.get("name") == "engine_plan":
            change = json.loads(last["content"])["preview"]["id"]
            msg = {"tool_calls": [{"id": "queue", "function": {
                "name": "engine_apply", "arguments": json.dumps({"id": change})}}]}
            finish = "tool_calls"
        elif last.get("name") == "engine_apply":
            self.server.fail_refresh = getattr(self.server, "break_review", False)
        elif last["content"] in ["invoke", "reordered"]:
            args = {"b": 1, "a": {"d": 2, "c": 3}} if last["content"] == "reordered" else {}
            msg = {"tool_calls": [{"id": "call", "function": {
                "name": "mcp__fixture__test99", "arguments": json.dumps(args)}}]}
            finish = "tool_calls"
        if req.get("stream"):
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b'data: {"choices":[{"delta":{"content":"OK"},"finish_reason":"stop"}],'
                             b'"usage":{"completion_tokens":1}}\n\ndata: [DONE]\n\n')
            return
        self.send({"choices": [{"message": msg, "finish_reason": finish}],
                   "usage": {"completion_tokens": 1}})


def check(root, spec, engine, http=None):
    project = root / "project"
    project.mkdir()
    skills = project / ".agents/skills/manual"
    skills.mkdir(parents=True)
    file = skills / "SKILL.md"
    file.write_text("---\nname: manual\ndescription: Check\nmanual-only: true\n---\nREAD ME")
    cfg = {"mcpServers": {"fixture": {**spec, "timeout_ms": 600}, "broken": {"url": "invalid"}}}
    (project / ".mcp.json").write_text(json.dumps(cfg))
    cmd = [BIN, "agent", "chat", "--json", "--workspace", project, "--non-stream",
           "--port", str(engine.server_port)]
    env = dict(os.environ, HOME=str(root), AMD_AGENT_HOME=str(root / "state"))
    data = subprocess.check_output(cmd, env=env, input=b"/mcp\n")
    assert not json.loads(data)["data"]["servers"]
    with subprocess.Popen([*cmd, "--trust-project", "--control-tools"], env=env, text=True,
                          stdin=subprocess.PIPE, stdout=subprocess.PIPE) as p:
        def line(s, error=None):
            p.stdin.write(s + "\n")
            p.stdin.flush()
            v = json.loads(p.stdout.readline())
            if error:
                assert error in v.get("error", ""), v
            else:
                assert "data" in v, v
                return v["data"]

        assert line("/skills")["skills"][0]["manual"]
        assert line("/skills manual")["active"] == ".agents/manual"
        for prompt in ["/run first", "/plan first", "/review first", "first"]:
            line(prompt)
            assert "READ ME" in engine.calls[-1]["messages"][0]["content"]
        line("/skills off")
        linked = skills.parent / "linked"
        linked.mkdir()
        (project / "linked.md").write_text("---\nname: linked\ndescription: Check\n---\nLINKED")
        (linked / "SKILL.md").symlink_to(project / "linked.md")
        large = skills.parent / "large"
        large.mkdir()
        (large / "SKILL.md").write_text("x" * 65537)
        assert "64 KiB" in line("/skills")["skipped"][0]
        line("/skills auto")
        line("$linked")
        assert "LINKED" in engine.calls[-1]["messages"][0]["content"]
        line("/plan do something else")
        assert "LINKED" not in engine.calls[-1]["messages"][0]["content"]
        line("/review $linked")
        assert "LINKED" in engine.calls[-1]["messages"][0]["content"]
        line("/skills manual")
        file.write_text(file.read_text() + "changed")
        line("task", "skill changed")
        line("/skills off")
        catalog = line("/mcp")
        assert "broken" in catalog["errors"][0]
        server, = catalog["servers"]
        assert not server["connected"]
        line("/mcp start fixture wrong", "inspect")
        start = "fixture " + server["id"]
        assert line("/mcp start " + start)["tool_count"] == 100
        assert line("/mcp")["loaded"] == []
        assert line("/mcp load fixture test99")["loaded"] == ["mcp__fixture__test99"]
        line("/skills auto")
        line("$manual")
        assert "READ ME" not in engine.calls[-1]["messages"][0]["content"]
        names = [t["function"]["name"] for t in engine.calls[-1]["tools"]]
        assert [n for n in names if n.startswith("mcp__")] == ["mcp__fixture__test99"]
        sizes = line("/context")["mcp"]
        assert 0 < sizes["delta"] == sizes["with"] - sizes["without"] < 1024, sizes
        print("100 registered, 1 injected, fixture tokenizer", sizes)
        line('/mcp allow fixture test99 {"a":{"c":3,"d":2},"b":1}')
        line("reordered")
        assert "done 0" in engine.calls[-1]["messages"][-1]["content"]
        line('/mcp allow fixture test99 {"different":1}')
        line("invoke")
        assert "differ" in engine.calls[-1]["messages"][-1]["content"], engine.calls[-1]["messages"][-1]
        line('/mcp allow fixture test99 {}')
        line("invoke")
        assert "done 0" in engine.calls[-1]["messages"][-1]["content"]
        line("invoke")
        assert "requires" in engine.calls[-1]["messages"][-1]["content"]
        line('/mcp session fixture test99 {}')
        line("invoke")
        assert "done 0" in engine.calls[-1]["messages"][-1]["content"]
        line("/mcp deny fixture test99")
        if "command" in spec:
            line("/mcp project fixture test99 {}")
            line("/mcp unload fixture test99")
            line("/mcp load fixture test99")
            line("invoke")
            assert "done 0" in engine.calls[-1]["messages"][-1]["content"]
            line("/mcp deny fixture test99")
        else:
            line("/mcp project fixture test99 {}", "isolated stdio")
        line("invoke")
        assert "requires" in engine.calls[-1]["messages"][-1]["content"]
        line('/mcp call fixture test0 {"password":"redacted"}', "withheld")
        assert len(line("/mcp list fixture")["tools"]) == 99
        assert not line("/mcp")["loaded"]
        call = "/mcp call fixture test0 "
        assert line(call + "{}")["untrusted_text"] == "done 0"
        line(call + '{"failure":"task-failed risk-limit"}', "task-failed risk-limit")
        line(call + '{"rpc":true}', "disk-full")
        large = line(call + '{"large":true}')
        assert len(large["untrusted_text"]) == 4096
        assert len(line("/mcp read " + large["object"] + " 8192")["untrusted_text"]) == 808
        line(call + '{"wait":true}', "timeout")
        assert line(call + "{}")["untrusted_text"] == "done 1"
        p.stdin.write(call + '{"wait":true}\n')
        p.stdin.flush()
        time.sleep(0.15)
        p.send_signal(signal.SIGINT)
        assert "cancelled" in json.loads(p.stdout.readline())["error"]
        assert line(call + "{}")["untrusted_text"] == "done 2"
        line("/mcp reconnect " + start)
        line("/mcp load fixture test0")
        if http:
            http.shutdown()
            http.server_close()
        else:
            line(call + '{"crash":true}', "outcome unknown")
        after = line("/mcp")
        assert not after["servers"][0]["connected"] and not after["loaded"]
        line("/mcp stop fixture")
        assert not line("/mcp")["servers"][0]["connected"]
        engine.break_review = True
        failed = line("request settings")
        assert failed["answer"] == "OK" and "503" in failed["control_review_error"]
        engine.break_review = False
        review = line("/plan request settings")["control_review"]
        assert review["origin"] == "model"
        assert line("/engine")["revision"] == 0
        accepted = line(review["confirm"])
        assert accepted["confirmed"] == "backend template accepted"
        assert accepted["readback"] is None
        assert accepted["next_request"]["effort"] == "low"
        line("next request")
        assert engine.calls[-1]["reasoning_effort"] == "low"
        line("/engine thinking=2048")
        line("/btw small question")
        assert engine.calls[-1]["thinking_budget_tokens"] == 768
        assert engine.calls[-1]["max_tokens"] == 1024
        line("/engine thinking=auto")
        engine.preview = "missing"
        line("/effort high", "missing advertised option readback")
        engine.preview = "mismatch"
        line("/effort high", "backend options changed")
        assert line("/engine")["settings"]["effort"] == "low"
        engine.preview = "match"
        verified = line("/effort high")
        assert verified["confirmed"] == "backend options verified"
        assert verified["readback"]["effort"] == "high"
        engine.preview = None
        p.stdin.close()
        assert p.wait(timeout=3) == 0


def run(engine):
    with ThreadingHTTPServer(("127.0.0.1", 0), Endpoint) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        with tempfile.TemporaryDirectory() as path:
            check(Path(path), {"url": f"http://127.0.0.1:{server.server_port}/mcp"}, engine, server)
        print("PASS HTTP")
    if os.getenv("CLI_HTTP_ONLY") == "1":
        print("BLOCKED stdio, no isolated user namespaces on this runner")
        return
    with tempfile.TemporaryDirectory() as path:
        check(Path(path), {"command": "/usr/bin/python3",
                           "args": ["-I", "-c", f"exec({(SERVER + LOOP)!r})"]}, engine)
        print("PASS stdio")


if __name__ == "__main__":
    with ThreadingHTTPServer(("127.0.0.1", 0), Engine) as server:
        server.calls = []
        server.preview = None
        threading.Thread(target=server.serve_forever, daemon=True).start()
        run(server)
        server.shutdown()
