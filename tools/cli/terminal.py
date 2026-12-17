"""Drive the compiled binary through a real PTY. No terminal emulator required."""
import fcntl
import json
import os
from pathlib import Path
import pty
import select
import struct
import subprocess
import tempfile
import termios
import time

BIN = os.getenv("HARNESS_CLI", "target/release/crimson")
F5 = b"\x1b[15~"
DOWN = b"\x1b[B"
ESC = b"\x1b"


class Terminal:
    def __init__(self, path, *args, w=80, h=24, session="test", color=False, bare=None):
        self.root = Path(path)
        self.workspace = self.root / "project"
        self.workspace.mkdir(exist_ok=True)
        self.env = dict(os.environ, AMD_AGENT_HOME=str(self.root / "sessions"), NO_COLOR="1")
        if color:
            self.env.pop("NO_COLOR", None)
            self.env["COLORTERM"] = "truecolor"
        self.master, self.slave = pty.openpty()
        self.original = termios.tcgetattr(self.slave)
        self.resize(w, h)
        cmd = [BIN, "agent", "chat", "--tui", "--workspace", self.workspace,
               "--session", session, *args]
        if bare is not None:
            cmd = [bare]
        self.proc = subprocess.Popen(cmd, cwd=self.workspace if bare is not None else None, stdin=self.slave, stdout=self.slave,
                                     stderr=self.slave, env=self.env, start_new_session=True,
                                     preexec_fn=lambda: fcntl.ioctl(0, termios.TIOCSCTTY, 0))
        self.data = b""

    def resize(self, w, h):
        fcntl.ioctl(self.slave, termios.TIOCSWINSZ, struct.pack("HHHH", h, w, 0, 0))
        if hasattr(self, "proc"):
            import signal
            self.proc.send_signal(signal.SIGWINCH)

    def send(self, keys):
        os.write(self.master, keys if isinstance(keys, bytes) else keys.encode())

    def until(self, text, timeout=4):
        needle = text if isinstance(text, bytes) else text.encode()
        end = time.monotonic() + timeout
        while needle not in self.data:
            if time.monotonic() > end or self.proc.poll() is not None:
                raise AssertionError((text, self.proc.poll(), self.data[-1400:]))
            if select.select([self.master], [], [], 0.1)[0]:
                self.data += os.read(self.master, 65536)
        found, self.data = self.data.split(needle, 1)
        return found + needle

    def close(self):
        try:
            if self.proc.poll() is None:
                self.send(b"\x15\x04")
                assert not self.proc.wait(timeout=3)
            assert termios.tcgetattr(self.slave) == self.original
        finally:
            if self.proc.poll() is None:
                self.proc.kill()
                self.proc.wait()
            os.close(self.master)
            os.close(self.slave)


def basic():
    with tempfile.TemporaryDirectory() as path:
        reply = Path(path) / "reply"
        reply.write_text(json.dumps([{"choices": [{"message": {"content": "OK \u001b]evil"},
                                                     "finish_reason": "stop"}],
                                      "usage": {"completion_tokens": 1}}]))
        term = Terminal(path, "--replay", reply)
        try:
            term.until("REPLAY")
            term.send("Grüße 水á")
            term.until("Grüße 水á")
            term.send(F5)
            term.until("Effort low")
            term.send(ESC)
            term.until("Crimson")
            term.until("Grüße 水á")
            term.send(F5)
            term.until("Effort low")
            term.send(DOWN + DOWN + b"\r")
            term.until("next request")
            term.until("REPLAY  low")
            term.send(F5)
            term.until("Effort low")
            term.send(DOWN * 7 + b"\r")
            term.until("Type a value")
            term.send("0.5")
            term.until("0.5|")
            term.send(ESC)
            # The numeric dialog itself also contains the draft. Wait for
            # the underlying transcript before sending a new Enter event.
            term.until("Crimson")
            term.until("Grüße 水á")
            term.send(b"\r")
            term.until("OK ]evil")
            term.send("/copy\r")
            term.until("Copy · select")
            term.until("OK ]evil")
            term.send(ESC)
            term.until("Turn finished")
            term.send(b"\x1b[200~/quit\nnot executed\x1b[201~")
            term.until("not executed")
            term.send(b"\x15/engine\r")
            term.until("Effort low")
            term.send(ESC)
            term.until("Turn finished")
            term.until("F5")
            for w, h in [(60, 20), (120, 40), (80, 24), (10, 3)]:
                term.resize(w, h)
                term.until(f"\x1b[{h};1H")
                if h > 5:
                    term.until("F5")
        finally:
            term.close()
        for flags in [[], ["--plain"], ["--json"]]:
            p = subprocess.run([BIN, "agent", "chat", "--tui", *flags, "--workspace",
                                term.workspace, "--replay", reply], env=term.env,
                               input=b"hello\n/quit\n", capture_output=True, check=True)
            assert b"\x1b" not in p.stdout and b"F5" not in p.stdout
            if "--json" in flags:
                assert json.loads(p.stdout)["schema"] == 1
        print("PASS PTY and pipe")


if __name__ == "__main__":
    basic()
