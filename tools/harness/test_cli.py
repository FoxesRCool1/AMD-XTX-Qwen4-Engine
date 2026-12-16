"""Linux process and parser integration tests. No real model required."""

import json
import os
import subprocess
import tempfile
import threading
import unittest
import zipfile
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

if __package__:
    from .compaction_cases import CompactionCases
    from .experiment_cases import ExperimentCases
    from .pin_cases import PinCases
    from .history_cases import HistoryCases
    from .session_state import saved
    from .swarm_cases import SwarmCases
else:
    from compaction_cases import CompactionCases
    from experiment_cases import ExperimentCases
    from pin_cases import PinCases
    from history_cases import HistoryCases
    from session_state import saved
    from swarm_cases import SwarmCases


class TestAgent(CompactionCases, ExperimentCases, HistoryCases, PinCases, SwarmCases, unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.project = self.root / "project"
        self.project.mkdir()
        self.env = dict(os.environ, AMD_AGENT_HOME=str(self.root / "state"))
        self.bin = os.getenv("HARNESS_CLI", "target/release/amd-engine")

    def saved(self, key):
        return saved(next(self.root.rglob("history.sqlite")), key)

    def cmd(self, sub, *args):
        return [self.bin, "agent", sub, "--workspace", self.project, "--json", *args]

    def call(self, *args):
        return json.loads(subprocess.check_output(self.cmd(*args), env=self.env))[
            "data"
        ]

    def endpoint(self, reply, window=32768, reject=None, vision=False, engine=None):
        class Fixture(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def send(self, value):
                self.send_response(200)
                self.end_headers()
                self.wfile.write(json.dumps(value).encode())

            def do_GET(self):
                self.send(
                    {"data": [{"meta": {"engine": {"seq_ctx": window, "seqs": 1, "mmproj": vision, **(engine or {})}}}]}
                )

            def do_POST(self):
                body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                if self.path == "/apply-template":
                    if reject and reject(body):
                        self.send_error(503)
                        return
                    self.send({"prompt": json.dumps(body["messages"])})
                elif self.path == "/tokenize":
                    self.send({"tokens": list(body["content"].encode())})
                elif self.path == "/v1/chat/completions":
                    self.send(reply(body))
                else:
                    self.send_error(404)

        server = ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        return ["--non-stream", "--port", str(server.server_port)]

    def test_checkpoint_is_local_and_never_implicit(self):
        for command, args in [
            ("run", ["--backend", "http"]),
            ("run", ["--backend", "native", "--task-pipe"]),
            ("btw", ["--backend", "native"]),
            ("run", ["--replay", "absent"]),
        ]:
            p = subprocess.run(
                self.cmd(command, *args, "--checkpoint", "test"), env=self.env,
                capture_output=True, check=False, timeout=5,
            )
            self.assertNotEqual(p.returncode, 0)
            self.assertIn(b"--checkpoint needs local native", p.stderr)

        def reply(req):
            self.assertNotIn("native_checkpoint", req)
            return {"choices": [{"message": {"content": "ok"}, "finish_reason": "stop"}],
                    "usage": {"completion_tokens": 1}}

        self.call("run", *self.endpoint(reply), "answer")
        self.assertFalse(list(self.root.rglob("*.ckpt")))

    def test_task_pipe(self):
        seen = []

        def reply(req):
            seen.append(req)
            if len(seen) == 1:
                call = {
                    "id": "tool-1",
                    "function": {"name": "read", "arguments": '{"path":"test.py"}'},
                }
                choice = {
                    "message": {"tool_calls": [call]},
                    "finish_reason": "tool_calls",
                }
            else:
                choice = {"message": {"content": "done"}, "finish_reason": "stop"}
            return {"choices": [choice], "usage": {"completion_tokens": 10}}

        p = subprocess.run(
            self.cmd("run", "--task-pipe", *self.endpoint(reply), "review"),
            text=True,
            input='{"id":"tool-1","exit":0,"output":"only inside task"}\n',
            capture_output=True,
            check=True,
            env=self.env,
            timeout=5,
        )
        call, result = [json.loads(line) for line in p.stdout.splitlines()]
        self.assertEqual(
            call, {"tool": "read", "args": {"path": "test.py"}, "id": "tool-1"}
        )
        self.assertEqual(result["data"]["status"]["counters"]["generated"], 20)
        self.assertIn("only inside task", seen[1]["messages"][-1]["content"])
        self.assertEqual(
            {s["function"]["name"] for s in seen[0]["tools"]},
            {"read", "patch", "terminal", "search"},
        )
        self.assertNotEqual(
            seen[0]["metadata"]["request_id"], seen[1]["metadata"]["request_id"]
        )
        self.assertEqual(seen[0]["metadata"]["turn_id"], seen[1]["metadata"]["turn_id"])

    def test_pipe_reuses_reads_and_skips_identical_timeout(self):
        requests = [
            ("read", {"path": "foo"}),
            ("read", {"path": "foo"}),
            ("terminal", {"command": "run tests"}),
            ("terminal", {"command": "run tests"}),
            ("read", {"path": "foo"}),
            ("terminal", {"command": "run tests one"}),
            ("terminal", {"command": "run tests"}),
        ]
        seen = []

        def reply(req):
            i = len(seen)
            seen.append(req)
            if i == len(requests):
                choice = {"message": {"content": "done"}, "finish_reason": "stop"}
            else:
                name, args = requests[i]
                call = {"id": str(i), "function": {"name": name, "arguments": json.dumps(args)}}
                choice = {"message": {"tool_calls": [call]}, "finish_reason": "tool_calls"}
            return {"choices": [choice], "usage": {"completion_tokens": 10}}

        actual = [0, 2, 4, 5, 6]
        responses = [
            json.dumps({"id": str(i), "exit": 124 if i == 2 else 0, "output": str(i)})
            for i in actual
        ]
        result = subprocess.run(
            self.cmd("run", "--task-pipe", *self.endpoint(reply), "fix"),
            text=True, input="\n".join(responses) + "\n", capture_output=True,
            check=True, env=self.env, timeout=10,
        )
        *calls, final = map(json.loads, result.stdout.splitlines())
        self.assertEqual([int(c["id"]) for c in calls], actual)
        counters = final["data"]["status"]["counters"]
        self.assertEqual((counters["tools"], counters["reused"]), (5, 2))
        messages = [m for m in seen[-1]["messages"] if m["role"] == "tool"]
        self.assertEqual([m["tool_call_id"] for m in messages], list(map(str, range(7))))
        outputs = [json.loads(m["content"]) for m in messages]
        self.assertTrue(outputs[1]["reused"])
        self.assertEqual(outputs[1]["output"], "0")
        self.assertTrue(outputs[3]["skipped"])
        self.assertEqual(outputs[4]["output"], "4")

    def test_workflow_timeout_preserves_tree(self):
        branches = []

        def reply(req):
            branches.append(req["metadata"]["branch_id"].rsplit("_", 1)[-1])
            if len(branches) == 1:
                return {
                    "choices": [
                        {
                            "message": {"content": "change only a.py"},
                            "finish_reason": "stop",
                        }
                    ],
                    "usage": {"completion_tokens": 8},
                }
            threading.Event().wait(3)
            return {}

        (self.project / "a.py").write_text("value = 1")
        flags = self.endpoint(reply)
        p = subprocess.run(
            self.cmd(
                "swarm",
                "--mode",
                "isolated-edit",
                "--check",
                "python",
                "--seconds",
                "1",
                *flags,
                "fix",
            ),
            env=self.env,
            check=False,
            capture_output=True,
            timeout=5,
        )
        self.assertNotEqual(p.returncode, 0)
        self.assertIn(b"workflow timeout", p.stderr)
        self.assertEqual(branches, ["P", "A"])
        self.assertEqual(self.call("diff")["diff"], "")
        self.assertEqual(self.call("tree")[-1]["kind"], "rejected")
        self.assertEqual(self.call("pin", "review again")["pins"], ["review again"])

    def test_disconnect_resume(self):
        arrived, closed = threading.Event(), threading.Event()

        class Server(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def do_GET(self):
                self.send_response(200)
                self.end_headers()
                self.wfile.write(b'{"data":[{"meta":{"engine":{"seq_ctx":131072}}}]}')

            def do_POST(self):
                self.rfile.read(int(self.headers["Content-Length"]))
                self.send_response(200)
                self.end_headers()
                if self.path == "/apply-template":
                    self.wfile.write(b'{"prompt":"test"}')
                elif self.path == "/tokenize":
                    self.wfile.write(b'{"tokens":[3]}')
                else:
                    call = {
                        "index": 0,
                        "id": "partial",
                        "function": {"name": "apply_patch", "arguments": "{"},
                    }
                    fragment = {"choices": [{"delta": {"tool_calls": [call]}}]}
                    self.wfile.write(
                        ("data: " + json.dumps(fragment) + "\n\n").encode()
                    )
                    arrived.set()
                    self.connection.settimeout(4)
                    if not self.rfile.read(1):
                        closed.set()

        with ThreadingHTTPServer(("127.0.0.1", 0), Server) as srv:
            threading.Thread(target=srv.serve_forever, daemon=True).start()
            self.addCleanup(srv.shutdown)
            args = self.cmd(
                "run", "--mode", "isolated-edit", "--port", str(srv.server_port), "fix"
            )
            with subprocess.Popen(args, env=self.env, stderr=subprocess.PIPE) as p:
                self.assertTrue(arrived.wait(5))
                self.assertEqual(self.call("status")["counters"]["calls"], 1)
                self.call("cancel")
                self.assertNotEqual(p.wait(timeout=4), 0)
                self.assertTrue(closed.wait(4))
        self.assertEqual(self.call("diff")["diff"], "")
        replay = self.root / "reply"
        replay.write_text(
            '[{"choices":[{"message":{"content":"done"},"finish_reason":"stop"}],'
            '"usage":{"completion_tokens":1}}]'
        )
        self.assertEqual(self.call("resume", "--replay", replay)["answer"], "done")
        self.assertEqual(self.call("recall")["messages"][0]["content"], "fix")

    def test_repeated_check_keeps_one_record_until_edit(self):
        (self.project / "test_probe.py").write_text(
            "import unittest\nclass Test(unittest.TestCase):\n"
            "    def test_example(self): self.assertTrue(True)\n"
        )
        def tool(i, name="run_check", **args):
            return {"id": str(i), "function": {"name": name, "arguments": json.dumps(args)}}

        calls = [
            tool(1), tool(2),
            tool(3, "apply_patch", path="note.txt", version="new", old="", new="done"),
            tool(4), tool(5),
        ]
        replay = self.root / "tools.json"
        replay.write_text(json.dumps([
            {"choices": [{"message": {"tool_calls": calls}, "finish_reason": "tool_calls"}],
             "usage": {"completion_tokens": 10}},
            {"choices": [{"message": {"content": "done"}, "finish_reason": "stop"}],
             "usage": {"completion_tokens": 1}},
        ]))
        result = self.call("run", "--replay", replay, "--mode", "isolated-edit",
                           "--check", "python", "update the note")
        status = result["status"]
        self.assertEqual(status["result"], "check passed")
        self.assertEqual(status["check"]["run"], "4")
        self.assertEqual(status["counters"]["checks"], 2)
        self.assertEqual(status["counters"]["tools"], 3)
        self.assertEqual(status["counters"]["reused"], 2)
        self.assertEqual(len(self.call("recall")["tests"]), 2)

    def test_sandbox_and_evidence(self):
        (self.project / "test_probe.py").write_text("""
import unittest,os,socket
class Test(unittest.TestCase):
    def test_no_host(self):
        self.assertFalse(os.path.exists('/var/run/docker.sock'))
        self.assertFalse(os.path.exists('/home'))
        self.assertFalse(os.path.exists('/dev/dri'))
        self.assertFalse(os.getenv('HOME'))
        self.assertFalse(os.getenv('AMD_AGENT_HOME'))
        self.assertEqual(os.getcwd(), '/work')
        with self.assertRaises(OSError):
            socket.create_connection(('127.0.0.1', 18971), 1)
""")
        first = self.call("check", "--check", "python")
        self.assertTrue(first["passed"], first)
        second = self.call("run", "--check", "python", "Teste es bitte nochmal.")
        self.assertNotEqual(first["run"], second["run"])
        self.assertTrue(self.call("status")["current"])
        self.call("fork", "alternative")
        self.assertFalse(self.call("btw", "Hast du das getestet?")["current"])
        self.call("switch", "main")
        self.assertTrue(self.call("status")["current"])

    def test_docx(self):
        path = self.root / "table.docx"
        with zipfile.ZipFile(path, "w") as z:
            z.writestr(
                "word/document.xml",
                '<w:document xmlns:w="urn:test"><w:body>'
                "<w:tbl><w:tr><w:tc>A</w:tc><w:tc>B</w:tc></w:tr></w:tbl></w:body></w:document>",
            )
        row = self.call("attach", path)
        self.assertIn("A\tB", next(self.root.rglob(row["text"])).read_text())

    def test_pdf_pages_and_missing_vision(self):
        # A text page followed by a page without a text layer.
        stream = b"BT /F1 14 Tf 12 70 Td (Example) Tj ET"
        objects = [
            b"<< /Type /Catalog /Pages 2 0 R >>",
            b"<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] /MediaBox [0 0 200 200] >>",
            b"<< /Type /Page /Parent 2 0 R /Resources << /Font << /F1 5 0 R >> >> /Contents 6 0 R >>",
            b"<< /Type /Page /Parent 2 0 R /Resources << >> >>",
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
            b"<< /Length %d >>\nstream\n%s\nendstream" % (len(stream), stream),
        ]
        data = bytearray(b"%PDF-1.4\n")
        offsets = bytearray(b"xref\n0 7\n0000000000 65535 f \n")
        for i, item in enumerate(objects, 1):
            offsets += b"%010d 00000 n \n" % len(data)
            data += b"%d 0 obj\n%s\nendobj\n" % (i, item)
        path = self.root / "table.pdf"
        trailer = b"trailer << /Size 7 /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % len(
            data
        )
        path.write_bytes(data + offsets + trailer)
        row = self.call("attach", path)
        text = next(self.root.rglob(row["text"])).read_text()
        self.assertIn("[page 1]\nExample", text)
        self.assertIn("[page 2]\n[no text, OCR required]", text)
        replay = self.root / "replay"
        replay.write_text("[]")
        image = Path("refs/vision/img/small100.png")
        if image.exists():
            p = subprocess.run(
                self.cmd("run", "--attach", image, "--replay", replay, "describe"),
                env=self.env,
                check=False,
                capture_output=True,
            )
            self.assertNotEqual(p.returncode, 0)
            self.assertIn(b"--mmproj", p.stderr)

if __name__ == "__main__":
    unittest.main()
