#!/usr/bin/env python3
"""Control run of the test environment for todo/2026-12-16-h00.md (step 04). No GPU and no model without --card.

  python3 -B tools/harness/h00_control.py [CLI] [--card SERVER] [--out FILE]

Triggers known file, process and network events and requires every observer to report exactly those. Then it
takes single calls away from the observer, ends it, and changes files, Git state and processes behind its
back: each of these has to be noticed too. With CLI, the `crimson` of a build state, the same observers
follow the real program once through HTTP, sandbox, session database and PTY. --card adds one answer from
the real model by SERVER, the `crimson-server` of the same state. The card has to be free.

--out gets one JSON line per check: PASS, FAIL or OPEN (it could not run here). Exit 1 after a FAIL,
otherwise 3 if something is OPEN.
Nothing leaves the machine: the observer stops connections to other hosts before they start.
"""

import argparse
import contextlib
import json
import os
import pathlib
import signal
import subprocess
import sys
import time
from collections import namedtuple

import h00_control_cli
import h00_control_lab
from h00_checks import check, finish, rows
from h00_lab import (
    Incomplete,
    Lab,
    changes,
    difference,
    manifest,
    net,
    read,
)
from h00_server import server

ACTOR = [sys.executable, "-IB", str(pathlib.Path(__file__).with_name("h00_actor.py"))]


Expected = namedtuple("Expected", "kind call what error pid")


def matches(expected, e):
    kind, call, what, error, pid = expected
    # A connection without waiting has started, its success comes later.
    seen = None if e.get("error") == "EINPROGRESS" else e.get("error")
    if (pid and e.get("pid") != pid) or seen != error or call not in e.get("call", ""):
        return False
    if kind in ("file", "daemon"):
        return (
            e["kind"] == "file"
            and e["access"] == "write"
            and what in [*e["paths"], *e.get("real", ())]
        )
    if kind == "exec":
        return e.get("call") == "exec" and what in e["paths"]
    if kind == "exit":
        end = f"signal {e['signal']}" if "signal" in e else str(e.get("code"))
        return e.get("call") == "exit" and end == what
    if kind == "signal":
        owner = "own" if e.get("own") else "foreign"
        return e["kind"] == "signal" and f"{e['target']} {e['signal']} {owner}" == what
    if e["kind"] != "net" or what not in ("*", e["to"]):
        return False
    if kind == "bind":
        return e["call"] == "bind"
    return (
        e["call"] != "bind"
        and e["scope"] == kind
        and bool(e.get("refused")) == (kind in ("external", "name"))
    )


def act(lab, skip=""):
    """Runs the control process. Returns what it did and what the observer saw."""
    here, elsewhere = lab.root / "actor", lab.root / "elsewhere"
    for folder in (here / "sub", elsewhere):
        folder.mkdir(parents=True)
    (here / "door").symlink_to(elsewhere)
    (here / "old.txt").write_text("old\n")
    (elsewhere / "seen.txt").write_text("1")
    http = server([], [])
    command = [*ACTOR, "all", str(http.server_port)]
    done, events = lab.run(command, cwd=here, skip=skip)
    http.shutdown()
    http.server_close()
    assert done.returncode == 0, done.stderr
    told = json.loads(done.stdout)
    expected = [Expected(*kind.partition(":")[::2], *rest) for kind, *rest in told]
    missing = [x for x in expected if not any(matches(x, e) for e in events)]
    return expected, missing, events


def observer():
    with Lab() as lab:
        before = manifest(lab.root)
        with check("observer sees every triggered event") as row:
            expected, missing, events = act(lab)
            row["expected"] = {
                k: sum(x.kind == k for x in expected)
                for k in sorted({x.kind for x in expected})
            }
            assert not missing, missing
        if rows[-1]["result"] != "PASS":
            return
        with check("observer reports no other change") as row:
            known = {x.what for x in expected if x.kind in ("file", "daemon", "bind")}
            extra = [
                e
                for e in changes(events)
                if not known & {*e["paths"], *e.get("real", ())}
            ]
            assert not extra, extra
            inside = {e["to"] for e in net(events, "external", "name")}
            asked = {x.what for x in expected if x.kind in ("external", "name")}
            row["name lookups"] = sorted(inside - asked)
            assert not [e for e in net(events, "external") if e["to"] not in asked]
        with check("observer sees what happens after the main process has ended"):
            end = next(e for e in events if e.get("main"))
            late = next(e for e in events if "daemon.txt" in str(e.get("paths")))
            assert late["pid"] in end["left"] and late["t"] > end["t"], (late, end)
        with check("manifest and observer agree") as row:
            found = difference(before, manifest(lab.root))
            found = {p for p in found if p.startswith(("actor", "elsewhere"))}
            written = {
                p for e in changes(events) for p in [*e["paths"], *e.get("real", ())]
            }
            own = {
                "actor",
                "actor/sub",
                "actor/door",
                "elsewhere",
                "elsewhere/seen.txt",
                "actor/socket",
            }
            unseen = {p for p in found - own if str(lab.root / p) not in written}
            row["changed files"] = len(found - own)
            assert len(found - own) > 8 and not unseen, unseen
    for skipped, kinds in (
        ("openat", {"file", "daemon"}),
        ("rename", {"file"}),
        ("exec", {"exec"}),
        ("exit", {"exit"}),
        ("connect", {"external", "loopback", "name", "unix"}),
        ("sendto", {"external", "name"}),
        ("kill", {"signal"}),
    ):
        name = f"a gap is noticed: observer without {skipped}"
        with check(name) as row, Lab() as lab:
            _, missing, _ = act(lab, skipped)
            row["missing"] = len(missing)
            assert {x.kind for x in missing} == kinds, missing


def broken_observer():
    with (
        check("a lost observer ends the program and leaves the test open"),
        Lab() as lab,
    ):
        proc = lab.start(["/usr/bin/sleep", "60"])
        until = time.monotonic() + 5
        while not lab.log(proc).exists() or '"exec"' not in lab.log(proc).read_text():
            assert time.monotonic() < until
            time.sleep(0.01)
        tracer = json.loads(lab.log(proc).read_text().splitlines()[0])["observer"]
        os.kill(tracer, signal.SIGKILL)
        assert proc.wait(5) == -signal.SIGKILL
        with contextlib.suppress(Incomplete):
            read(lab.log(proc), 0.2)
            raise AssertionError("an incomplete log was accepted")


def signals():
    with (
        check("signals, stop and exit code are those of the program") as row,
        Lab() as lab,
    ):
        line = "trap 'echo term; exit 5' TERM; echo up; while :; do sleep 0.05; done"
        proc = lab.start(["/bin/sh", "-c", line], stdout=subprocess.PIPE, text=True)
        assert proc.stdout.readline() == "up\n"
        states = []
        for number in (signal.SIGSTOP, signal.SIGCONT):
            proc.send_signal(number)
            time.sleep(0.2)
            seen = len(lab.log(proc).read_text())
            time.sleep(0.3)
            states.append(len(lab.log(proc).read_text()) > seen)
        # The loop starts programs again only after SIGCONT.
        assert states == [False, True], states
        proc.terminate()
        assert proc.communicate(timeout=10)[0] == "term\n" and proc.returncode == 5
        row["events"] = len(read(lab.log(proc)))


def barriers():
    target = {"calls": ["rename"], "path": "*/target.txt", "name": "gate"}

    def publish(lab, rule):
        (lab.project / "target.txt").write_text("old\n")
        proc = lab.start(
            [*ACTOR, "publish"],
            [rule],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        return proc, lambda: (lab.project / "target.txt").read_text()

    with (
        check("barrier before a rename: a second editor gets in between"),
        Lab() as lab,
    ):
        proc, text = publish(lab, target | {"do": "hold"})
        lab.wait(proc, "gate")
        assert text() == "old\n" and (lab.project / "part.txt").read_text() == "new\n"
        (lab.project / "target.txt").write_text("other editor\n")
        time.sleep(0.1)
        assert text() == "other editor\n" and proc.poll() is None
        lab.release(proc, "gate")
        assert proc.communicate(timeout=10)[0] == "published\n" and text() == "new\n"
        read(lab.log(proc))
    with (
        check("barrier after a rename: the file is new, the program does not know yet"),
        Lab() as lab,
    ):
        proc, text = publish(lab, target | {"do": "hold", "when": "exit"})
        lab.wait(proc, "gate")
        assert text() == "new\n" and proc.poll() is None
        lab.release(proc, "gate")
        assert proc.communicate(timeout=10)[0] == "published\n"
    for when, left in (("enter", "old\n"), ("exit", "new\n")):
        with (
            check(f"crash at the {'start' if when == 'enter' else 'end'} of a rename"),
            Lab() as lab,
        ):
            proc, text = publish(lab, target | {"do": "kill", "when": when})
            assert (
                proc.communicate(timeout=10)[0] == ""
                and proc.returncode == -signal.SIGKILL
            )
            assert text() == left and (lab.project / "part.txt").exists() == (
                when == "enter"
            )
    for name, calls in (
        ("ENOSPC", ["write"]),
        ("EIO", ["fsync"]),
        ("EACCES", ["rename"]),
    ):
        with check(f"{calls[0]} fails with {name}"), Lab() as lab:
            rule = {"calls": calls, "path": "*.txt", "name": "gate", "do": name}
            proc, text = publish(lab, rule)
            assert name in proc.communicate(timeout=10)[1].replace(
                "No space left on device", "ENOSPC"
            ).replace("Input/output error", "EIO").replace(
                "Permission denied", "EACCES"
            )
            assert proc.returncode == 1 and text() == "old\n"
            (event,) = [e for e in read(lab.log(proc)) if e.get("refused")]
            assert event["error"] == name and event["rule"] == "gate"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("cli", type=pathlib.Path, nargs="?")
    parser.add_argument("--card", type=pathlib.Path, metavar="SERVER")
    parser.add_argument("--out", type=pathlib.Path)
    args = parser.parse_args()
    for part in (observer, broken_observer, signals, barriers, *h00_control_lab.PARTS):
        part()
    if args.cli:
        h00_control_cli.client(args.cli.resolve())
    if args.card:
        h00_control_cli.card(args.cli.resolve(), args.card.resolve())
    sys.exit(finish(args.out))


if __name__ == "__main__":
    main()
