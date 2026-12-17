"""T11: discovery, change, approval, timeout and stop of real local MCP servers."""

import json
import os
import subprocess
import threading
import unittest

import base
import fake
import mcp_server
from fake import call, names


class Mcp(base.Case):
    def drive(self, spec):
        (self.project / ".mcp.json").write_text(json.dumps({"mcpServers": {"house": spec}}))
        wish = {"args": {"floor": 0}}

        def reply(request):
            last = request["messages"][-1]
            if last["role"] == "user" and "meter" in last["content"]:
                return {"tool_calls": [call("mcp__house__read_meter", wish["args"])]}
            return {"content": "ok"}

        server = self.endpoint(reply)
        cmd = [*self.cmd("chat", "--trust-project", "--tool-routing", "bm25", port=server.port)]
        p = subprocess.Popen(cmd, env=self.env, text=True, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.addCleanup(p.stdout.close)

        def line(text, fails=False):
            print(text, file=p.stdin, flush=True)
            row = json.loads(p.stdout.readline())
            self.assertEqual("error" in row, fails, row)
            return row["error"] if fails else row["data"]

        ask = "Read the water meter in the cellar"
        result = lambda: fake.last_result(server.requests[-1])
        (info,) = line("/mcp")["servers"]
        self.assertFalse(info["connected"])
        start = f"house {info['id']}"
        self.assertEqual(line("/mcp start " + start)["tool_count"], 100)
        # 100 registered, a handful shown, and a visible tool still has no permission.
        line(ask)
        shown = [n for n in names(server.requests[-1]) if n.startswith("mcp__")]
        self.assertIn("mcp__house__read_meter", shown)
        self.assertLessEqual(len(shown), 5)
        self.assertIn("must approve", result()["error"])
        line("/mcp load house read_meter")
        line(ask)
        self.assertIn("requires /mcp allow", result()["error"])
        line('/mcp allow house read_meter {"floor":0}')
        wish["args"] = {"floor": 1}
        line(ask)
        self.assertIn("differ from approval", result()["error"])
        wish["args"] = {"floor": "0"}
        line(ask)
        self.assertIn("expected integer", result()["error"])
        wish["args"] = {"floor": 0}
        line(ask)
        self.assertIn("meter says 42, call 1", result()["untrusted_text"])
        line(ask)
        self.assertIn("requires /mcp allow", result()["error"])
        # A listing with one tool less replaces the whole source at once.
        self.assertEqual(len(line("/mcp list house")["tools"]), 99)
        line("call the removed one named mcp__house__gone")
        self.assertNotIn("mcp__house__gone", names(server.requests[-1]))
        wish["args"] = {"floor": 0, "wait": True}
        line('/mcp allow house read_meter {"floor":0,"wait":true}')
        self.assertIn("timeout, outcome unknown", line(ask, fails=True))
        before = len(server.requests)
        self.assertIn("unresolved effect", line(ask, fails=True))
        self.assertEqual(len(server.requests), before)
        self.assertEqual(len(self.events("tool_start")), len(self.events("tool_end")) + 1)
        line("/new second")
        line("hello")
        self.assertFalse([n for n in names(server.requests[-1]) if n.startswith("mcp__")])
        line("/mcp start " + start)
        line(ask)
        self.assertTrue([n for n in names(server.requests[-1]) if n.startswith("mcp__")])
        line("/mcp stop house")
        line("hello")
        self.assertFalse([n for n in names(server.requests[-1]) if n.startswith("mcp__")])
        self.assertIn("unknown or forbidden tool", line(ask, fails=True))
        p.stdin.close()
        self.assertEqual(p.wait(10), 0)

    def test_http(self):
        server, spec, scope = mcp_server.http()
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        self.drive(spec)
        self.assertEqual(scope["state"]["calls"], 1, "exactly one approved call ran")

    @base.sandboxed
    def test_stdio(self):
        self.drive(mcp_server.stdio())


if __name__ == "__main__":
    os.umask(0o077)
    unittest.main()
