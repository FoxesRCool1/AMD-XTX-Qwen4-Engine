"""Private tmux server, isolated replay and captures of the visible panes."""
import json
import os
from pathlib import Path
import shlex
import subprocess
import tempfile
import time
from terminal import BIN

with tempfile.TemporaryDirectory() as path:
    root = Path(path)
    project = root / "project"
    project.mkdir()
    replay = root / "reply"
    replay.write_text(json.dumps([{"choices": [{"message": {"content": "Ready."},
                                                  "finish_reason": "stop"}],
                                   "usage": {"completion_tokens": 1}}]))
    env = dict(os.environ, AMD_AGENT_HOME=str(root / "state"))
    cmd = [os.getenv("TMUX_BIN", "tmux"), "-f", "/dev/null", "-S", str(root / "socket")]

    def tmux(*args):
        return subprocess.check_output(cmd + list(args), env=env, text=True)

    def capture(needle):
        for _ in range(60):
            pane = tmux("capture-pane", "-p")
            if needle in pane:
                print(pane)
                break
            time.sleep(0.05)
        else:
            raise AssertionError((needle, pane))

    launch = shlex.join([str(Path(BIN).resolve()), "agent", "chat", "--tui", "--workspace",
                         str(project), "--replay", str(replay)])
    tmux("new-session", "-d", "-x", "120", "-y", "40", launch + "; echo shell-return; sleep 4")
    try:
        capture("REPLAY")
        tmux("send-keys", "-l", "Grüße 水á " * 12)
        for width, height in [(120, 40), (80, 24), (60, 20)]:
            tmux("resize-window", "-x", str(width), "-y", str(height))
            tmux("send-keys", "F5")
            capture("Effort low")
            tmux("send-keys", "Escape")
            capture("AMD Engine")
        tmux("send-keys", "C-u", "/engine", "Enter")
        capture("Effort low")
        tmux("send-keys", "Escape")
        capture("AMD Engine")
        tmux("send-keys", "hello", "Enter")
        capture("Ready.")
        tmux("send-keys", "C-d")
        capture("shell-return")
        print("PASS tmux")
    finally:
        tmux("kill-server")
