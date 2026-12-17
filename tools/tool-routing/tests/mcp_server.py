"""A small local MCP server for both transports. 100 tools first, 99 after the first listing.

Server behaviour follows tools/cli/extensions.py on feat/harness-cli-tui.
"""

import json
import sys
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

SOURCE = r'''
import sys,json
state={"lists":0,"calls":0}
def serve(req):
    method=req["method"]
    if "id" not in req:
        return None
    if method=="initialize":
        data={"protocolVersion":"2025-06-18","capabilities":{"tools":{}}}
    elif method=="tools/list":
        state["lists"]+=1
        tools=[{"name":"job%d"%i,"description":"Batch job number %d"%i,"inputSchema":{"type":"object","properties":{}}} for i in range(98)]
        tools.append({"name":"read_meter","description":"Read the water meter in the cellar","inputSchema":{"type":"object","properties":{"floor":{"type":"integer"},"wait":{"type":"boolean"}},"required":["floor"]}})
        if state["lists"]==1:
            tools.append({"name":"gone","description":"Removed after the first listing","inputSchema":{"type":"object"}})
        data={"tools":tools}
    elif method=="tools/call":
        if req["params"]["arguments"].get("wait"):
            return "silent"
        state["calls"]+=1
        data={"content":[{"type":"text","text":"meter says 42, call %d"%state["calls"]}]}
    return {"jsonrpc":"2.0","id":req["id"],"result":data}
'''
LOOP = '''
for line in sys.stdin:
    v=serve(json.loads(line))
    if isinstance(v,dict):
        print(json.dumps(v),flush=True)
'''


def stdio():
    return {"command": "/usr/bin/python3", "args": ["-I", "-c", f"exec({(SOURCE + LOOP)!r})"],
            "timeout_ms": 600}


def http():
    scope = {}
    exec(SOURCE, scope)

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_POST(self):
            msg = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            out = scope["serve"](msg)
            if out == "silent":
                time.sleep(1.5)
                return
            self.send_response(200 if out else 202)
            sse = msg["method"] == "tools/call"
            self.send_header("Content-Type", "text/event-stream" if sse else "application/json")
            self.end_headers()
            if out:
                data = json.dumps(out)
                self.wfile.write((f"data: {data}\n\n" if sse else data).encode())

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    return server, {"url": f"http://127.0.0.1:{server.server_port}/mcp", "timeout_ms": 600}, scope


if __name__ == "__main__":
    sys.exit("imported by test_mcp.py")
