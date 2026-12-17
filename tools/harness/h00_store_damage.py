"""T12 of todo/2026-12-16-h00.md: damage, crashes and a full disk. The last confirmed state has to stay readable."""

import json
import os
import shutil
import signal
import sqlite3
import subprocess
import sys
from contextlib import closing

from h00_checks import Open, check
from h00_effects_trust import Chat
from h00_lab import Lab, difference, manifest
from h00_server import server
from h00_store_fixtures import rows
from h00_store_upgrade import CALLS, agent, pins

PINS = ["rule 0", "rule 1", "rule 2"]
DB = "history.sqlite"


def session(lab, cli):
    (lab.project / "app.py").write_text("x = 1\n")
    for text in PINS:
        code, _, error, _ = agent(lab, cli, f"pin {text}")
        assert code == 0, error
    (path,) = lab.sessions.glob("*/default")
    return path


def emptied(path):
    (path / DB).write_bytes(b"")


def header_only(path):
    """A valid database without any table, as SQLite leaves it when it creates one."""
    (path / DB).unlink()
    with closing(sqlite3.connect(path / DB)) as db:
        db.execute("pragma journal_mode=WAL").fetchall()


def garbage(path):
    (path / DB).write_bytes(b"x" * 4096 + (path / DB).read_bytes()[4096:])


def cut(path):
    data = (path / DB).read_bytes()
    (path / DB).write_bytes(data[: len(data) // 8192 * 4096])


def page(path):
    data = (path / DB).read_bytes()
    (path / DB).write_bytes(data[:4096] + b"\xa5" * 4096 + data[8192:])


def wal_only(path):
    """Everything is still in the WAL, and the database file is empty. SQLite deletes such a WAL on opening."""
    with closing(sqlite3.connect(path / DB)) as db:
        db.execute("pragma wal_autocheckpoint=0")
        db.execute("create table later(a)")
        db.commit()
        shutil.copy(path / f"{DB}-wal", path / "kept")
    (path / "kept").rename(path / f"{DB}-wal")
    emptied(path)


def objects(path):
    shutil.rmtree(path / "objects")


DAMAGE = {
    "the database is empty": emptied,
    "the database is missing": lambda path: (path / DB).unlink(),
    "the database has no tables": header_only,
    "the database starts with garbage": garbage,
    "the database is cut in half": cut,
    "one page is garbage": page,
    "an empty database lies beside a full WAL": wal_only,
    "the objects are missing": objects,
}


def damaged(cli):
    for name, harm in DAMAGE.items():
        with check(f"T12 {name}: refused and left alone") as row, Lab() as lab:
            path = session(lab, cli)
            shutil.copytree(path, lab.root / "good")
            harm(path)
            before = manifest(path)
            for words in ("pin New", "tree", "recall", "status", "gc"):
                code, out, error, _ = agent(lab, cli, words)
                found = difference(before, manifest(path))
                assert not found, (words, found)
                # The index of the last status can lie outside the damaged page.
                assert code or (words == "status" and harm is page), (words, out)
                assert not code or str(path) in error, (words, error)
                row[words] = error.replace(str(path), "$SESSION").strip()[:260]
            # The other sessions of the project still work, and the list names the broken one.
            code, _, error, _ = agent(lab, cli, "pin Elsewhere", session="second")
            assert code == 0, error
            http = server([], [])
            chat = Chat(lab, cli, http, "--session", "second")
            listed = {s["name"]: s["title"] for s in chat("/sessions")["sessions"]}
            row["listed as"] = listed.get("default")
            if harm not in (page, objects):
                assert "cannot be read" in listed["default"], listed
            chat.end()
            http.shutdown()
            found = difference(before, manifest(path))
            assert not found, ("/sessions", found)
            # The copy of the user brings everything back.
            shutil.rmtree(path)
            shutil.copytree(lab.root / "good", path)
            assert pins(lab, cli) == PINS


def first_steps(cli):
    """A session that was never finished is no damage: the next start has to succeed."""
    with check("T12 killed at each step of creating a session") as row:
        row["steps"] = {}
        for call in CALLS:
            for when in ("enter", "exit"):
                number = 1
                while number < 400:
                    with Lab() as lab:
                        (lab.project / "app.py").write_text("x = 1\n")
                        rule = {
                            "name": "at",
                            "calls": [call],
                            "path": f"{lab.sessions}/*",
                        }
                        rule |= {
                            "access": "write",
                            "nth": number,
                            "when": when,
                            "do": "kill",
                        }
                        code, _, _, _ = agent(lab, cli, "pin First", [rule])
                        if code != -signal.SIGKILL:
                            break
                        done, _, error, _ = agent(lab, cli, "pin Second")
                        assert done == 0, (call, number, when, error)
                        found = pins(lab, cli)
                        assert found in (["Second"], ["First", "Second"]), (
                            call,
                            number,
                            found,
                        )
                    number += 1
                if number > 1:
                    row["steps"][f"{call} {when}"] = number - 1
        assert sum(row["steps"].values()) > 60, row["steps"]


def turns(cli):
    """Stop in the middle of a turn. What was confirmed before stays, and the session can go on."""
    for do in ("kill", "ENOSPC"):
        with check(f"T12 a turn meets {do} at each write of the session") as row:
            number, messages = 1, set()
            while number < 400:
                with Lab() as lab:
                    path = session(lab, cli)
                    _, before = rows(path / DB)
                    http = server(["Answer."], [])
                    rule = {
                        "name": "at",
                        "calls": ["pwrite64", "fdatasync", "renameat2"],
                    }
                    rule |= {
                        "path": f"{path}/*",
                        "nth": number,
                        "do": do,
                        "keep": do != "kill",
                    }
                    line = [str(cli), "agent", "run", "--non-stream", "--workspace"]
                    line += [
                        str(lab.project),
                        "--port",
                        str(http.server_port),
                        "Question",
                    ]
                    done, events = lab.run(line, rules=[rule])
                    http.shutdown()
                    if not any(e["kind"] == "rule" or e.get("rule") for e in events):
                        break
                    if done.returncode > 0:
                        text = (
                            done.stderr.replace(str(path), "$SESSION")
                            .strip()
                            .splitlines()[-1]
                        )
                        messages.add(text[:300])
                    assert pins(lab, cli) == PINS, number
                    code, out, error, _ = agent(lab, cli, "status --json")
                    assert code == 0, (number, error)
                    if json.loads(out)["data"]["pending"]:
                        assert agent(lab, cli, "restore last")[0] == 0, number
                    code, _, error, _ = agent(lab, cli, "pin Later")
                    assert code == 0 and pins(lab, cli) == [*PINS, "Later"], (
                        number,
                        error,
                    )
                    _, after = rows(path / DB)
                    assert after[: len(before)] == before, number
                number += 1
            row["steps"], row["messages"] = number - 1, sorted(messages)
            assert number > 10
            assert all("$SESSION" in m for m in messages), row["messages"]


# Runs inside an own mount namespace, where the store lies on a file system of a few hundred KiB.
FULL = """
import json, os, pathlib, subprocess, sys
cli, project, store, notes = sys.argv[1:]
def agent(*words):
    line = [cli, "agent", words[0], "--workspace", project, *words[1:]]
    done = subprocess.run(line, capture_output=True, text=True, stdin=subprocess.DEVNULL)
    return done.returncode, done.stdout, done.stderr
assert agent("pin", "Keep this")[0] == 0
told = {"attached": 0}
for number in range(200):
    note = pathlib.Path(notes, f"{number}.md")
    note.write_bytes(os.urandom(6000).hex().encode())
    code, out, error = agent("attach", str(note))
    if code:
        told["error"] = error
        break
    if number % 6 == 5:
        assert agent("restore", "2")[0] in (0, 2)
    told["attached"] += 1
status = os.statvfs(store)
told["free"] = status.f_bavail * status.f_frsize
told["reads"] = [agent(w)[0] for w in ("status", "tree", "recall", "diff")]
told["pins"] = json.loads(agent("recall")[1])["pins"]
filler = pathlib.Path(store, "filler")
if filler.exists():
    filler.unlink()
code, _, error = agent("pin", "After making room")
told["after making room"] = [code, error, json.loads(agent("recall")[1])["pins"]]
print(json.dumps(told))
"""


def full_disk(cli):
    with check("T12 a really full disk") as row, Lab() as lab:
        (lab.project / "app.py").write_text("x = 1\n")
        notes = lab.root / "notes"
        notes.mkdir()
        lab.sessions.mkdir()
        script = (
            f"mount -t tmpfs -o size=900k none {lab.sessions} && head -c 200000 /dev/zero "
            f'>{lab.sessions}/filler && exec "$@"'
        )
        command = [
            "unshare",
            "-rm",
            "sh",
            "-c",
            script,
            "sh",
            sys.executable,
            "-IB",
            "-c",
            FULL,
        ]
        done = subprocess.run(
            [*command, str(cli), str(lab.project), str(lab.sessions), str(notes)],
            env=lab.env,
            capture_output=True,
            text=True,
            check=False,
            timeout=120,
        )
        if "Operation not permitted" in done.stderr:
            raise Open("no user namespace with mounts")
        assert done.returncode == 0, done.stderr[-1500:]
        told = json.loads(done.stdout)
        told["error"] = told["error"].replace(str(lab.root), "$ROOT").strip()[-400:]
        row |= told
        assert told["attached"] > 2 and "$ROOT/sessions" in told["error"], told
        assert told["reads"] == [0, 0, 0, 0] and told["pins"] == ["Keep this"], told
        assert told["after making room"][0] == 0, told
        assert told["after making room"][2] == ["Keep this", "After making room"], told


def crashed_wal(cli):
    with (
        check("T12 the state after a crash, with everything in the WAL") as row,
        Lab() as lab,
    ):
        (lab.project / "app.py").write_text("x = 1\n")
        http = server([], [])
        chat = Chat(lab, cli, http)
        for text in PINS:
            chat(f"/pin {text}")
        (path,) = lab.sessions.glob("*/default")
        row["bytes"] = {
            p.name: p.stat().st_size for p in path.iterdir() if p.name.startswith(DB)
        }
        assert row["bytes"][f"{DB}-wal"] > row["bytes"][DB]
        os.kill(chat.proc.pid, signal.SIGKILL)
        chat.proc.wait()
        http.shutdown()
        assert (path / f"{DB}-wal").stat().st_size > 0
        assert pins(lab, cli) == PINS
        assert agent(lab, cli, "pin Later")[0] == 0 and pins(lab, cli) == [
            *PINS,
            "Later",
        ]


def run(cli):
    for part in (damaged, crashed_wal, full_disk, first_steps, turns):
        part(cli)
