"""T13 of todo/2026-12-16-h00.md: long, binary and endless output of everything the client listens to."""

import contextlib
import json
import os
import pathlib
import subprocess
import threading
import time
import zlib

from h00_checks import check
from h00_effects_trust import Chat
from h00_lab import Lab, descendants
from h00_run_idle import drain, plain
from h00_server import server
from h00_sessions import call

LINE = "'x' * 99 + '\\n'"
# What a test prints before it ends. Python writes its own verdict to stderr, behind all of this.
PRINTS = {
    "a few lines": "print('hello')",
    "2 MB on stdout": f"[sys.stdout.write({LINE}) for _ in range(20000)]",
    "2 MB on stderr": f"[sys.stderr.write({LINE}) for _ in range(20000)]",
    "both at once, 2 MB each": f"[(sys.stdout.write({LINE}), sys.stderr.write({LINE})) for _ in range(20000)]",
    "200 MB without a line end": "[sys.stdout.write('x' * (1 << 20)) for _ in range(200)]",
    "2 MB of all byte values on stderr": "[sys.stderr.buffer.write(bytes(range(256)) * 16) for _ in range(512)]",
}
BOUND = 1 << 20
# One tool that answers with as many bytes as asked for, and one that floods before it answers.
TOOL = """
import json, sys
for line in sys.stdin:
    q = json.loads(line)
    if "id" not in q: continue
    if q["method"] == "initialize":
        r = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}}
    elif q["method"] == "tools/list":
        r = {"tools": [{"name": "much", "inputSchema": {"type": "object", "properties": {}}}]}
    else:
        n = q["params"]["arguments"]["bytes"]
        if n < 0:
            while True: sys.stdout.write("x" * 65536)
        r = {"content": [{"type": "text", "text": "y" * n}]}
    print(json.dumps({"jsonrpc": "2.0", "id": q["id"], "result": r}), flush=True)
"""


def source(body, good):
    return (
        "import sys, unittest\nclass T(unittest.TestCase):\n    def test(self):\n"
        f"        {body}\n        sys.stdout.flush()\n        self.assertTrue({good})\n"
    )


class Peak:
    """Highest resident memory of a process in MiB."""

    def __init__(self, pid):
        self.pid, self.mib = pid, 0
        threading.Thread(target=self.follow, daemon=True).start()

    def follow(self):
        with contextlib.suppress(OSError, ValueError, IndexError):
            while True:
                text = pathlib.Path(f"/proc/{self.pid}/status").read_text()
                self.mib = max(self.mib, int(text.split("VmHWM:")[1].split()[0]) >> 10)
                time.sleep(0.02)


def once(lab, cli, http, *options):
    command = [cli, "agent", "run", "--json", "--port", http.server_port]
    command += ["--workspace", lab.project, *options, "Go"]
    pipes = {"stdout": subprocess.PIPE, "stderr": subprocess.PIPE, "text": True}
    proc = subprocess.Popen(
        [str(c) for c in command], env=lab.env, cwd=lab.project, **pipes
    )
    peak = Peak(proc.pid)
    try:
        out, err = proc.communicate(timeout=90)
    finally:
        proc.kill()
    return proc.returncode, out, err, peak.mib


def checks(cli):
    for name, body in PRINTS.items():
        for good in (True, False):
            word = "passes" if good else "fails"
            with check(f"T13 a test that {word}, {name}") as row, Lab() as lab:
                (lab.project / "test_app.py").write_text(source(body, good))
                http = server([[call("run_check")], "Done."], [])
                code, out, err, row["client MiB"] = once(
                    lab, cli, http, "--check", "python"
                )
                http.shutdown()
                assert code == 0, err[-400:]
                found = json.loads(out)["data"]["status"]["check"]
                row["kept"] = size = (
                    next(lab.sessions.rglob(f"objects/{found['artifact']}"))
                    .stat()
                    .st_size
                )
                row["left out"] = found.get("left_out")
                assert found["exit"] == (0 if good else 1), found
                assert found["valid"] and found["passed"] == good, (
                    f"exit {found['exit']}, but valid={found['valid']} passed={found['passed']}"
                )
                assert size <= BOUND + 4096 and row["client MiB"] < 64
                assert ("OK" if good else "FAILED (failures=1)") in found["tail"]
                if name != "a few lines":
                    assert row["left out"], "nothing says that output is missing"
                    told = http.seen[-1]["messages"][-1]["content"]
                    assert "left_out" in told, "the model is not told"
                else:
                    assert row["left out"] is None
                assert not descendants()


def extension(cli):
    with (
        check("T13 an extension that answers too much or without end") as row,
        Lab() as lab,
    ):
        home = lab.home / ".amd-engine"
        home.mkdir()
        spec = {"command": "/usr/bin/python3", "args": ["-I", "-c", f"exec({TOOL!r})"]}
        (home / "mcp.json").write_text(json.dumps({"mcpServers": {"big": spec}}))
        http = server([], [])
        chat = Chat(lab, cli, http, watched=False)
        peak = Peak(chat.proc.pid)
        start = next(s["id"] for s in chat("/mcp")["servers"] if s["name"] == "big")
        for size, error in ((1000, None), (3 << 20, "transport"), (-1, "transport")):
            chat(f"/mcp start big {start}")
            assert any("import json, sys" in c for c in descendants().values())
            chat(f'/mcp call big much {{"bytes": {size}}}', error)
            if error:
                # The rest of the answer must never be read as the answer to another call.
                chat('/mcp call big much {"bytes": 1}', "start server first")
                assert not any("import json, sys" in c for c in descendants().values())
        chat.end()
        row["client MiB"] = peak.mib
        assert peak.mib < 64
        http.shutdown()
        assert not descendants()


def answers(cli):
    long = "word " * (4 << 20)
    for name, reply, error in (
        ("20 MB of text", long, "response too large"),
        (
            "a call with 20 MB of arguments",
            [call("read_range", path=long)],
            "response too large",
        ),
    ):
        with check(f"T13 the model answers with {name}") as row, Lab() as lab:
            http = server([reply], [])
            code, _, err, row["client MiB"] = once(lab, cli, http, "--non-stream")
            http.shutdown()
            assert code == 2 and error in err, (code, err[-300:])
            assert row["client MiB"] < 256 and len(http.seen) == 1
    with (
        check("T13 1.2 MB of text in 133,000 pieces, keys stay usable") as row,
        Lab() as lab,
    ):
        http = server([("word " * 79 + "line\n") * 3000], [])
        http.piece = 1 << 16
        with plain(lab, cli, "--port", str(http.server_port), w=120) as term:
            term.until("fixture")
            peak = Peak(term.proc.pid)
            term.send("Go\r")
            term.until("word word")
            waits = []
            while b"Turn finished" not in term.data and len(waits) < 400:
                asked = time.monotonic()
                term.send(b"z")
                term.until(b"z", 5)
                waits.append(round((time.monotonic() - asked) * 1000))
                term.data = term.data[-200:]
                drain(term, 0.02)
            row["client MiB"], row["slowest key ms"] = peak.mib, max(waits)
            row["keys"] = len(waits)
            assert peak.mib < 200 and max(waits) < 500 and len(waits) < 400, row
        http.shutdown()


def pdf(pages, lines):
    """A small file that unfolds into 2,800 characters in each line of each page."""
    text = b"BT /F1 8 Tf 8 TL 1 14300 Td\n"
    text += b"".join(b"(" + (b"%07d " % i) * 350 + b") '\n" for i in range(lines))
    data = zlib.compress(text + b"ET", 9)
    kids = b" ".join(b"%d 0 R" % (5 + i) for i in range(pages))
    page = b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 14400 14400]"
    page += b"/Resources<</Font<</F1 3 0 R>>>>/Contents 4 0 R>>"
    parts = [
        b"<</Type/Catalog/Pages 2 0 R>>",
        b"<</Type/Pages/Count %d/Kids[%s]>>" % (pages, kids),
        b"<</Type/Font/Subtype/Type1/BaseFont/Courier>>",
        b"<</Length %d/Filter/FlateDecode>>stream\n%s\nendstream" % (len(data), data),
        *[page] * pages,
    ]
    out, at = b"%PDF-1.4\n", []
    for number, part in enumerate(parts, 1):
        at.append(len(out))
        out += b"%d 0 obj\n%s\nendobj\n" % (number, part)
    end = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(parts) + 1)
    out += b"".join(b"%010d 00000 n \n" % a for a in at)
    tail = b"trailer<</Size %d/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF\n"
    return out + tail % (len(parts) + 1, end)


def documents(cli):
    with check("T13 a 12 KB PDF with 54 MB of text") as row, Lab() as lab:
        path = lab.project / "big.pdf"
        path.write_bytes(pdf(64, 300))
        row["file KiB"] = path.stat().st_size >> 10
        http = server([], [])
        code, _, err, row["client MiB"] = once(lab, cli, http, "--attach", path)
        http.shutdown()
        assert code == 2 and "oversized document" in err, (code, err[-300:])
        assert row["client MiB"] < 32 and not http.seen
        assert not descendants()
    with (
        check("T13 T14 the terminal stays usable while a PDF is read") as row,
        Lab() as lab,
    ):
        path = lab.project / "slow.pdf"
        path.write_bytes(pdf(64, 40))
        http = server([], [])
        with plain(lab, cli, "--port", str(http.server_port), w=120) as term:
            term.until("fixture")
            term.send(f"/attach {path}\r")
            until = time.monotonic() + 5
            while not any("pdftotext" in c for c in descendants().values()):
                assert time.monotonic() < until, "the parser never ran"
            asked = time.monotonic()
            term.send("typed")
            term.until("typed", 30)
            row["key ms"] = round((time.monotonic() - asked) * 1000)
            busy = any("/input" in c for c in descendants().values())
            term.send(b"\x1b")
            asked = time.monotonic()
            while any("/input" in c for c in descendants().values()):
                time.sleep(0.01)
            row["parser gone after ms"] = round((time.monotonic() - asked) * 1000)
            assert busy and row["key ms"] < 500, row
            assert row["parser gone after ms"] < 500, row
            term.until("cancelled")
        http.shutdown()


def unwritable(cli):
    """A full disk behind a redirected output, and a reader that has gone."""
    for where in ("stdout", "stderr"):
        for name in ("full", "closed"):
            with (
                check(f"T13 {where} {name}: the client ends, the session stays") as row,
                Lab() as lab,
            ):
                http = server(["Hello.", "Again."], [])
                if name == "full":
                    target = os.open("/dev/full", os.O_WRONLY)
                else:
                    reading, target = os.pipe()
                    os.close(reading)
                pipes = {"stdout": subprocess.PIPE, "stderr": subprocess.PIPE}
                command = [cli, "agent", "run", "--json", "--workspace", lab.project]
                command += ["--port", http.server_port, "Hi"]
                first = subprocess.run(
                    [str(c) for c in command],
                    env=lab.env,
                    cwd=lab.project,
                    check=False,
                    **pipes | {where: target},
                )
                os.close(target)
                err = (first.stderr or b"").decode()
                row["exit"], row["told"] = first.returncode, err[-200:]
                assert first.returncode != 101 and "panicked" not in err, row
                if where == "stderr":
                    assert json.loads(first.stdout)["data"]["answer"] == "Hello."
                code, _, err, _ = once(lab, cli, http)
                http.shutdown()
                assert code == 0, err
                assert "Hello." in json.dumps(http.seen[-1]["messages"])


def run(cli):
    checks(cli)
    extension(cli)
    answers(cli)
    documents(cli)
    unwritable(cli)
