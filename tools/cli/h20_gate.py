"""A local disposable test process blocked until the observer releases it."""
from pathlib import Path
import time

GATE = ("import os, signal, unittest\nclass Gate(unittest.TestCase):\n"
        "    def test_check(self):\n        os.kill(os.getpid(),signal.SIGSTOP)\n")


def stopped_check(pid, marker=b"unittest"):
    # Only a child of this test CLI running the named synthetic fixture.
    def find(parent):
        try:
            proc = Path("/proc") / str(parent)
            if (proc / "stat").read_text().split()[2] == "T" and marker in (proc / "cmdline").read_bytes():
                return int(parent)
            for task in (proc / "task").iterdir():
                for child in (task / "children").read_text().split():
                    result = find(child)
                    if result:
                        return result
        except FileNotFoundError:
            pass
    until = time.monotonic() + 6
    while time.monotonic() < until:
        child = find(pid)
        if child:
            return child
        time.sleep(0.02)
    raise AssertionError("sandboxed test did not reach its barrier")
