"""Bare-command PTY checks. Only the test companion can be started. No GPU."""
import json
import os
from pathlib import Path
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
import unittest

from terminal import BIN, Terminal

ENDPOINT = ("127.0.0.1", 8090)
HELPER = """
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
import json, os, sys
Path(__file__).with_suffix('.json').write_text(json.dumps([os.getpid(),os.getcwd(),sys.argv[1:]]))
class Listing(BaseHTTPRequestHandler):
    def do_GET(self):
        assert self.path == '/v1/models'
        self.send_response(200)
        self.end_headers()
        meta = {'chat_protocol':'amd-engine-chat-v1','engine':{'seq_ctx':131072,'seqs':1}}
        self.wfile.write(json.dumps({'data':[{'id':'launcher-fixture','meta':meta}]}).encode())
HTTPServer(('127.0.0.1',8090),Listing).serve_forever()
"""


def listening():
    with socket.socket() as sock:
        sock.settimeout(1)
        return sock.connect_ex(ENDPOINT) == 0


class Launcher(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if listening():
            raise unittest.SkipTest("local port 8090 already in use")

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.cli = self.root / "installed" / "crimson"
        self.cli.parent.mkdir()
        shutil.copy(BIN, self.cli)
        self.link = self.root / "crimson"
        self.link.symlink_to(self.cli)
        self.server = self.cli.with_name("crimson-server")
        self.record = self.server.with_suffix(".json")
        self.helper(HELPER)

    def helper(self, src):
        self.server.write_text(f"#!{sys.executable}\n" + src)
        self.server.chmod(0o700)

    def open(self):
        t = Terminal(self.root, w=120, h=32, bare=self.link)
        self.addCleanup(t.close)
        return t

    def test_auto_start_and_stop(self):
        t = self.open()
        startup = t.until("launcher-fixture", 8)
        self.assertIn(b"Empty project", startup)
        pid, cwd, args = json.loads(self.record.read_text())
        self.assertEqual(Path(cwd), t.workspace)
        self.assertEqual(args, ["--offline", "--host", "127.0.0.1", "--port", "8090"])
        t.send(b"\x04")
        self.assertEqual(t.proc.wait(timeout=4), 0)
        self.assertFalse(listening())
        with self.assertRaises(ProcessLookupError):
            os.kill(pid, 0)

    def test_reuse_standalone(self):
        proc = subprocess.Popen([self.link, "server"], stderr=subprocess.DEVNULL)
        self.addCleanup(proc.wait, 4)
        self.addCleanup(proc.terminate)
        for _ in range(100):
            if listening():
                break
            time.sleep(.025)
        self.assertTrue(listening())
        t = self.open()
        t.until("launcher-fixture")
        t.send(b"\x04")
        self.assertEqual(t.proc.wait(timeout=4), 0)
        self.assertIsNone(proc.poll())
        self.assertTrue(listening())
        self.assertEqual(json.loads(self.record.read_text())[0], proc.pid)

    def test_startup_error_is_visible(self):
        self.helper("import sys\nsys.exit('model files missing')\n")
        t = self.open()
        t.until("model files missing")
        self.assertEqual(t.proc.wait(timeout=4), 2)

    def test_missing_companion(self):
        self.server.unlink()
        t = self.open()
        t.until("Install crimson-server beside crimson")
        self.assertEqual(t.proc.wait(timeout=4), 2)

    def test_reject_other_listener(self):
        with socket.socket() as listener:
            listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            listener.bind(ENDPOINT)
            listener.listen()
            listener.settimeout(3)
            t = self.open()
            listener.accept()[0].close()
            with listener.accept()[0] as conn:
                self.assertIn(b"GET /v1/models ", conn.recv(4096))
                conn.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}")
            t.until("not a compatible Crimson server")
            self.assertEqual(t.proc.wait(timeout=4), 2)
            self.assertFalse(self.record.exists())

    def test_cancel_startup(self):
        self.helper("import sys, time\nprint('waiting',file=sys.stderr)\n"
                    "from pathlib import Path\nPath(__file__).with_suffix('.json').touch()\ntime.sleep(30)\n")
        t = self.open()
        for _ in range(100):
            if self.record.exists():
                break
            time.sleep(.025)
        self.assertTrue(self.record.exists())
        t.proc.send_signal(signal.SIGINT)
        t.until("startup cancelled")
        self.assertEqual(t.proc.wait(timeout=4), 2)

    def test_no_terminal(self):
        result = subprocess.run([self.link], input=b"", capture_output=True, timeout=3)
        self.assertEqual(result.returncode, 2)
        self.assertIn(b"crimson server", result.stderr)
        self.assertFalse(self.record.exists())


if __name__ == "__main__":
    unittest.main()
