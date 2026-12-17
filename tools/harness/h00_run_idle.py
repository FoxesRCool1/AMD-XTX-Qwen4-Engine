"""T22 of todo/2026-12-16-h00.md, section 3B: what an open terminal does while nobody uses it.

Each cell is one terminal client with its own project and scripted server. All cells run at the same time,
each of them twice: alone for CPU time, wakeups and memory, and under the observer for program starts and
connections. The values come from /proc and from the observer, never from the client."""

import contextlib
import functools
import json
import os
import pathlib
import select
import threading
import time
from unittest import mock

from h00_checks import check
from h00_lab import Lab, descendants, net, read, starts
from h00_server import Hold, server

TICK = os.sysconf("SC_CLK_TCK")
# `Terminal` takes the environment of this process while it starts, so only one starts at a time.
STARTING = threading.Lock()
# name: (tracked files, trusted, server, hide the Git field)
CELLS = {
    "100 files": (100, False, "there", False),
    "5,000 files": (5000, False, "there", False),
    "20,000 files": (20000, False, "there", False),
    "100 files, trusted": (100, True, "there", False),
    "5,000 files, trusted": (5000, True, "there", False),
    "20,000 files, trusted": (20000, True, "there", False),
    "5,000 files, trusted, Git hidden": (5000, True, "there", True),
    "100 files, no server": (100, False, "absent", False),
    "100 files, server hangs": (100, False, "hangs", False),
    "100 files, server starts halfway": (100, False, "late", False),
}


def project(lab, files):
    (lab.home / ".gitconfig").write_text(
        "[user]\n\tname = Lab\n\temail = lab@example.org\n"
    )
    for i in range(files):
        path = lab.project / f"part{i // 500}/file{i}.py"
        path.parent.mkdir(exist_ok=True)
        path.write_text(f"value = {i}\n")
    lab.git("init", "-q", "-b", "main")
    lab.git("add", "-A")
    lab.git("commit", "-qm", "First")


def opened(lab, cli, *args, **size):
    """A terminal client that is not observed."""
    import terminal

    with (
        mock.patch.dict(os.environ, lab.env, clear=True),
        mock.patch.object(terminal, "BIN", str(cli)),
    ):
        return terminal.Terminal(lab.root, *args, **size)


@contextlib.contextmanager
def plain(lab, cli, *args, **size):
    """Like `lab.terminal`, but not observed: for measurements."""
    term = opened(lab, cli, *args, **size)
    try:
        yield term
    finally:
        term.close()


def drain(term, seconds=0.0):
    """Reads what the client has drawn, so that it never waits for the terminal."""
    until = time.monotonic() + seconds
    while True:
        left = max(0, until - time.monotonic())
        if not select.select([term.master], [], [], min(left, 0.2))[0]:
            if not left:
                return
            continue
        term.data += os.read(term.master, 65536)


def usage(pid):
    """CPU seconds of the process and of its ended children, wakeups, memory, files and threads."""
    proc = pathlib.Path(f"/proc/{pid}")
    stat = (proc / "stat").read_text().rpartition(")")[2].split()
    status = {}
    for task in (proc / "task").iterdir():
        for line in (task / "status").read_text().splitlines():
            key, _, value = line.partition(":")
            if key.endswith("ctxt_switches"):
                status[key] = status.get(key, 0) + int(value)
            elif key == "VmRSS":
                status[key] = int(value.split()[0])
    return {
        "own cpu s": (int(stat[11]) + int(stat[12])) / TICK,
        "children cpu s": (int(stat[13]) + int(stat[14])) / TICK,
        "wakeups": status["voluntary_ctxt_switches"],
        "rss KiB": status["VmRSS"],
        "files": len(list((proc / "fd").iterdir())),
        "threads": len(list((proc / "task").iterdir())),
    }


def cell(cli, name, seconds, watched, out):
    files, trust, there, hide = CELLS[name]
    with Lab() as lab:
        project(lab, files)
        if hide:
            (lab.home / ".amd-engine").mkdir()
            (lab.home / ".amd-engine/tui.json").write_text('{"hide": ["git"]}')
        http = server([], [], listen=there not in ("absent", "late"))
        if there == "hangs":
            http.always = Hold()
        options = ["--port", str(http.server_port), *["--trust-project"] * trust]
        row = {"cell": name, "watched": watched, "seconds": seconds}
        client = lab.terminal if watched else functools.partial(plain, lab)
        with contextlib.ExitStack() as stack:
            with STARTING:
                term = stack.enter_context(client(cli, *options, w=160))
            drain(term, 15)
            before = None if watched else usage(term.proc.pid)
            start = time.monotonic()
            while (gone := time.monotonic() - start) < seconds:
                if there == "late" and gone > seconds / 2:
                    there = "there"
                    http.listen()
                    listening = time.monotonic()
                    term.until("fixture", 120)
                    row["late server seen after s"] = round(
                        time.monotonic() - listening, 1
                    )
                term.data = b""
                drain(term, min(5, seconds - gone))
            if not watched:
                after = usage(term.proc.pid)
                for key in ("own cpu s", "children cpu s", "wakeups"):
                    row[key] = round(after[key] - before[key], 2)
                for key in ("rss KiB", "files", "threads"):
                    row[key] = [before[key], after[key]]
            # The first action after the pause must not wait for a slow timer.
            asked = time.monotonic()
            term.send("abc")
            term.until("abc")
            row["echo ms"] = round((time.monotonic() - asked) * 1000, 1)
            lab.git("switch", "-qc", "renamed")
            term.send("d")
            if not hide:
                asked = time.monotonic()
                term.until("renamed", 30)
                row["new branch shown after s"] = round(time.monotonic() - asked, 1)
        if watched:
            events = read(lab.log(term.proc))
            git = [e for e in starts(events) if e["paths"][0].endswith("/git")]
            row["git starts"] = len(git)
            row["connections"] = len(net(events, "loopback"))
            assert not net(events, "external", "name")
            assert next(e for e in events if e.get("main"))["left"] == []
        http.always = None
        http.shutdown() if there != "absent" else http.server_close()
    out.append(row)


def run(cli, seconds):
    out, jobs, errors = [], [], []

    def guarded(*args):
        try:
            cell(*args)
        except BaseException as e:  # noqa: BLE001
            errors.append(f"{args[1]}: {type(e).__name__}: {e}"[:400])

    with check(f"T22 ten terminals, each idle for {seconds} s, twice") as row:
        for name in CELLS:
            for watched in (False, True):
                job = threading.Thread(
                    target=guarded, args=(cli, name, seconds, watched, out)
                )
                job.start()
                jobs.append(job)
        for job in jobs:
            job.join()
        assert not errors, errors
        assert not descendants(), descendants()
        row["cells"] = sorted(
            out, key=lambda r: (list(CELLS).index(r["cell"]), r["watched"])
        )
    return {(r["cell"], r["watched"]): r for r in out}


if __name__ == "__main__":
    import sys

    for found in run(pathlib.Path(sys.argv[1]).resolve(), int(sys.argv[2])).values():
        print(json.dumps(found))
