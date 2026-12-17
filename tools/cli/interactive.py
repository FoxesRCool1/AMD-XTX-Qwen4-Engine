"""Focus, history, stopped streams and queued work against the deterministic SSE fixture."""
from http.server import ThreadingHTTPServer
import json
from pathlib import Path
import tempfile
import threading
from unittest.mock import patch
from terminal import ESC, F5, Terminal
from measure import Replay


def keys(root):
    prefs = root / ".amd-engine"
    prefs.mkdir()
    (prefs / "tui.json").write_text(json.dumps({"keys": {"f8": "f5"}}))
    replies = root / "reply"
    replies.write_text("[]")
    with patch.dict("os.environ", HOME=str(root), VISUAL="/usr/bin/false"):
        term = Terminal(root, "--replay", replies, "--ascii")
    try:
        term.until("REPLAY")
        term.send("keep")
        term.until("> keep|")
        term.send(b"\x03")
        term.until("Draft kept")
        term.send(b"\x05")
        term.until("editor failed")
        term.until("> keep|")
        term.send(b"\x1b[19~")
        term.until("Effort low")
        term.send(ESC)
        term.until("AMD Engine")
        term.until("> keep|")
        term.send(b"\x15/status\r")
        term.until("Status")
        term.send(ESC)
        term.until("AMD Engine")
        term.send(b"\x12")
        term.until("History")
        term.send("stat")
        term.until("> /status")
        term.send(b"\r")
        term.until("> /status|")
        term.send(b"\x15")
        term.until("> |")
        assert not list((root / "sessions").rglob("draft-*.txt"))
    finally:
        term.close()
    print("PASS draft recovery, shortcut remap and editor failure")


def reconnect(root):
    # Reserve the port without listening until after the first refresh fails.
    with ThreadingHTTPServer(("127.0.0.1", 0), Replay, bind_and_activate=False) as server:
        server.server_bind()
        term = Terminal(root, "--port", str(server.server_port), w=120)
        try:
            term.until(f"127.0.0.1:{server.server_port}")
            term.until("--port")
            server.server_activate()
            threading.Thread(target=server.serve_forever, daemon=True).start()
            try:
                term.until("fixture  auto", timeout=6)
                term.send("/new different\r")
                term.until("different / main")
                term.until("fixture  auto")
            finally:
                server.shutdown()
        finally:
            term.close()
    print("PASS connection hint, late server and session switch")


def busy(root, port):
    term = Terminal(root, "--port", str(port))
    try:
        term.until("fixture  auto")
        term.send("load\r")
        term.until("stream open")
        private = '/mcp call local tool {"q":"private"}'
        term.send(private)
        term.until("> " + private)
        term.send(b"\x1b\r")
        term.until("Use Enter for commands")
        term.until("> " + private)
        term.send("\x15/btw Hast du das getestet?\r")
        term.until("Status · active job")
        term.until("unverified")
        term.send(ESC)
        term.until("stream open")
        term.send("one\rtwo\r")
        term.until("2 queued")
        term.send("/queue\r")
        term.until("Queue · Del")
        term.until("> one")
        term.send(b"\x1b[C")
        term.until("  two")
        term.until("> one")
        term.send(b"\x1b[3~")
        term.until("1 queued")
        term.until("> two")
        term.send(b"\r")
        term.until("> two▏")
        term.send(F5)
        term.until("Effort low")
        term.send(ESC)
        term.until("stream open")
        term.until("> two▏")
        term.send(ESC)
        term.until("cancelled")
        term.until("> two▏")
        term.send(b"\x15/status\r")
        term.until("unverified")
        term.send(ESC)
        term.until("Ready")
    finally:
        term.close()
    print("PASS live status, queue order, delete, edit, modal Esc and cancellation")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as path:
        keys(Path(path))
    with tempfile.TemporaryDirectory() as path:
        reconnect(Path(path))
    with ThreadingHTTPServer(("127.0.0.1", 0), Replay) as srv:
        srv.rate = 300
        threading.Thread(target=srv.serve_forever, daemon=True).start()
        with tempfile.TemporaryDirectory() as path:
            busy(Path(path), srv.server_port)
        srv.shutdown()
