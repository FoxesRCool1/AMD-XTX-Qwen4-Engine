"""Drive all five engine tabs and dashboards with one recorded exchange."""
from pathlib import Path
import tempfile
from unittest.mock import patch
from terminal import ESC, F5, Terminal

RIGHT = b"\x1b[C"
LEFT = b"\x1b[D"


def panels(root):
    recording = Path(__file__).with_name("recording.json")
    editor = Path(root) / "editor"
    editor.write_text("""#!/bin/sh
printf edited > "$1"
""")
    editor.chmod(0o700)
    with patch.dict("os.environ", HOME=str(root), VISUAL=str(editor)):
        term = Terminal(root, "--replay", recording, w=120, h=40)

    def back():
        term.send(ESC)
        term.until("Turn finished")
        term.until("> unfinished▏")

    try:
        term.until("REPLAY")
        term.send("demo\r")
        term.until("Recorded answer.")
        term.until("Turn finished")
        term.send("unfinished")
        term.until("> unfinished▏")
        term.send(F5)
        term.until("Engine · General 1/5")
        for tab, label in [
            ("Performance 2/5", "private native worker only"),
            ("Agents 3/5", "scheduler owned"),
            ("Context 4/5", "Automatic compaction"),
            ("Tools 5/5", "Project extensions"),
            ("General 1/5", "Refresh worker state"),
        ]:
            term.send(RIGHT)
            term.until("Engine · " + tab)
            term.until(label)
        term.send(LEFT)
        term.until("Engine · Tools 5/5")
        back()

        term.send(b"\x1b[18~")
        term.until("Status · last completion")
        term.until("REPLAY · fixture")
        term.until("Decode 247.0 tok/s · prefill 200.0 tok/s")
        term.until("First text 150.0 ms · elapsed 4300.0 ms")
        term.until("End-to-end 114.9 tok/s · 110.0 rounds/s")
        term.until("MTP accepted [##################------] 300/400 75.0%")
        term.until("GPU memory, energy and temperature · unreported")
        back()

        term.send(b"\x1bOR")
        term.until("Context · F3")
        term.until("REPLAY · byte estimate")
        term.until("Inspect or omit tool output")
        back()

        term.send(b"\x1bOS")
        term.until("Swarm · F4")
        term.until("4 logical roles · 1 worker slot · serial")
        term.until("C Review · no events")
        term.until("Start disabled")
        back()

        term.send(b"\x1b[17~")
        term.until("Skills and MCP")
        term.send(b"\r")
        term.until("MCP · explicit local connections")
        term.until("No registered servers")
        back()
        term.send(b"\x1bOQ")
        term.until("Sessions · current project")
        back()
        term.send(b"\x10profile")
        term.until("Profile mode")
        term.send(b"\r")
        term.until("Profiles · select to preview")
        back()
        term.send(b"\x05")
        term.until("> edited▏")
        assert not list((Path(root) / "sessions").rglob("draft-*.txt"))
        term.send(b"\x1a")
        term.until("> unfinished▏")
    finally:
        term.close()
    print("PASS PTY tabs, telemetry, context, roles, skills and command palette")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as root:
        panels(root)
