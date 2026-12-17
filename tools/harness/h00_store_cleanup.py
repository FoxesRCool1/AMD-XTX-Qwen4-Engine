"""T11 and T18 of todo/2026-12-16-h00.md: what cleanup may delete, and what sessions share."""

import json
import os
import signal
import subprocess

from h00_checks import check
from h00_effects_trust import ASK_TOOL, EXTENSION, Chat, results
from h00_lab import Lab, changes, descendants, difference, manifest, read
from h00_server import server
from h00_sessions import call
from h00_store_fixtures import KEY
from h00_store_upgrade import agent, collect, pins

DB = "history.sqlite"


def grow(lab, cli, session="default", count=6):
    """Revisions that collection can expire, with an attachment that nothing refers to afterwards."""
    for i in range(count):
        note = lab.root / f"note-{session}-{i}.md"
        note.write_text(f"{session} {i}\n" * 300)
        assert agent(lab, cli, f"attach {note}", session=session)[0] == 0
    code, _, error, _ = agent(lab, cli, "restore 1", session=session)
    assert code == 0, error
    return next(lab.sessions.glob(f"*/{session}"))


def foreign(path):
    """Files in the store that the agent did not write, or that somebody else uses as well."""
    objects = path / "objects"
    (objects / ("a" * 64)).write_text("a file of the user with a name like an object")
    (objects / ("b" * 64)).symlink_to("/etc/hostname")
    (objects / ("c" * 64)).mkdir()
    (objects / "notes.txt").write_text("notes")
    (path / "read-cache").mkdir(exist_ok=True)
    (path / "read-cache" / ("d" * 64)).write_text("unknown")
    copied = objects / ("e" * 64)
    copied.write_text("with the mark of another file")
    copied.chmod(0o600)
    os.setxattr(copied, KEY, f"1:1:object:{'e' * 64}".encode())
    own = [
        p
        for p in sorted(objects.iterdir())
        if p.is_file() and p.stat().st_mode & 0o77 == 0
    ]
    unused = [p for p in own if b"default " in p.read_bytes()]
    os.link(unused[0], path.parent.parent.parent / "second-name")
    os.removexattr(unused[1], KEY)
    return {p.name for p in (*objects.iterdir(), *(path / "read-cache").iterdir())} - {
        p.name for p in own if p not in (unused[0], unused[1], copied)
    }


def cleanup(cli):
    with check("T11 cleanup deletes only its own unused files") as row, Lab() as lab:
        (lab.project / "app.py").write_text("x = 1\n")
        path = grow(lab, cli)
        kept = foreign(path)
        before = manifest(lab.sessions)
        line = [str(cli), "agent", "gc", "--workspace", str(lab.project), "--keep", "1"]
        done, events = lab.run(line)
        report = json.loads(done.stdout)
        assert not report["applied"] and report["unused_objects"] > 2, report
        row["preview"] = report["unused_objects"]
        deleted = [e for e in changes(events) if e["call"].startswith("unlink")]
        assert not [e for e in deleted if DB not in str(e)]
        for words in (
            "cache clean",
            "cache clean --dry-run",
            "storage",
            "doctor",
            "cache list",
        ):
            assert lab.run([str(cli), *words.split(), "--json"])[0].returncode == 0
        assert not (found := difference(before, manifest(lab.sessions))), found
        code, out, error = collect(lab, cli)
        assert code == 0, error
        report = json.loads(out)
        after = manifest(lab.sessions)
        gone = {
            p.rsplit("/", 1)[1]
            for p, how in difference(before, after).items()
            if how == "removed"
        }
        row["deleted"], row["kept foreign files"] = len(gone), len(kept)
        assert len(gone) + report.get("packed_objects", 0) == report["unused_objects"]
        assert not gone & kept, gone & kept
        assert lab.run([str(cli), "cache", "clean", "--apply"])[0].returncode == 0
        again = json.loads(collect(lab, cli)[1])
        assert again["unused_objects"] == 0 and again["expired_projections"] == 0, again
        names = {p.name for p in path.rglob("*")}
        assert kept <= names and (lab.root / "second-name").read_text().startswith(
            "default"
        )
        assert agent(lab, cli, "recall")[0] == 0 and agent(lab, cli, "tree")[0] == 0


def stopped_collection(cli):
    with check("T11 collection killed at each deletion, then repeated") as row:
        for when in ("enter", "exit"):
            number = 1
            while number < 100:
                with Lab() as lab:
                    (lab.project / "app.py").write_text("x = 1\n")
                    path = grow(lab, cli, count=2)
                    agent(lab, cli, "pin Stays")
                    rule = {
                        "name": "at",
                        "calls": ["unlink", "pwrite64"],
                        "path": f"{path}/*",
                    }
                    rule |= {"nth": number, "when": when, "do": "kill"}
                    code, _, error = collect(lab, cli, rules=[rule])
                    if code == 0:
                        break
                    assert code == -signal.SIGKILL, error
                    assert pins(lab, cli) == ["Stays"], number
                    code, _, error = collect(lab, cli)
                    assert code == 0, (number, error)
                    assert json.loads(collect(lab, cli)[1])["unused_objects"] == 0, (
                        number
                    )
                    assert pins(lab, cli) == ["Stays"], number
                number += 1
            row[when] = number - 1
            assert number > 4


def locks(cli):
    with (
        check("T18 reader, writer and collection at the same time") as row,
        Lab() as lab,
    ):
        (lab.project / "app.py").write_text("x = 1\n")
        path = grow(lab, cli)
        line = [
            str(cli),
            "agent",
            "gc",
            "--workspace",
            str(lab.project),
            "--keep",
            "1",
            "--apply",
        ]
        pipe = {"stdout": subprocess.PIPE, "stderr": subprocess.PIPE, "text": True}
        gate = {
            "name": "gate",
            "calls": ["unlink"],
            "path": f"{path}/objects/*",
            "do": "hold",
        }
        proc = lab.start(line, [gate], **pipe)
        lab.wait(proc, "gate")
        for words in ("status", "recall", "pin New", "gc"):
            code, _, error, _ = agent(lab, cli, words)
            row[f"{words}, during collection"] = error.strip()
            assert code and (
                "collection in progress" in error or "session busy" in error
            ), error
        # Without contents: opening a file that collection has leased would wait for 45 s.
        before = manifest(path, 0)
        code = lab.run([str(cli), "cache", "clean", "--apply"])[0].returncode
        assert code == 0 and not difference(before, manifest(path, 0))
        lab.release(proc, "gate")
        _, error = proc.communicate(timeout=20)
        assert proc.returncode == 0, error
        # A chat that is open: reading works, writing and collecting do not.
        http = server([], [])
        chat = Chat(lab, cli, http)
        chat("/pin Open")
        assert agent(lab, cli, "status")[0] == 0 and pins(lab, cli) == ["Open"]
        code, _, error, _ = agent(lab, cli, "pin Second writer")
        row["second writer"] = error.strip()
        assert code and "session busy" in error, error
        code, _, error = collect(lab, cli)
        row["collection, chat open"] = error.strip()
        assert code and "session busy" in error, error
        chat.end()
        http.shutdown()
        # A reader in the middle of its work holds off the collection.
        agent(lab, cli, "pin More")
        gate = {
            "name": "gate",
            "calls": ["openat"],
            "path": f"{path}/{DB}",
            "do": "hold",
        }
        line = [str(cli), "agent", "recall", "--workspace", str(lab.project)]
        proc = lab.start(line, [gate], **pipe)
        lab.wait(proc, "gate")
        code, _, error = collect(lab, cli)
        row["collection, reader active"] = error.strip()
        assert code and "active readers" in error, error
        lab.release(proc, "gate")
        out, error = proc.communicate(timeout=20)
        assert proc.returncode == 0 and "More" in out, error
        read(lab.log(proc))


def apart(cli):
    with check("T18 equal names and two sessions stay apart") as row, Lab() as lab:
        first = lab.project
        second = lab.root / "elsewhere/project"
        second.mkdir(parents=True)
        for root, text in ((first, "first"), (second, "second")):
            (root / "app.py").write_text(f"name = '{text}'\n")
            (root / ".mcp.json").write_text(
                json.dumps({"mcpServers": {"probe": EXTENSION}})
            )
        options = ["--trust-project"]
        http = server(
            [[call("read_range", path="app.py")], "Read.", ASK_TOOL, "Used."], []
        )
        chat = Chat(lab, cli, http, *options)
        chat("/pin Only the first")
        chat("Read app.py.")
        (known,) = chat("/mcp")["servers"]
        chat(f"/mcp start probe {known['id']}")
        chat("/mcp load probe look")
        # A permission for the project, the widest one there is.
        chat("/mcp project probe look {}")
        chat("Use the tool.")
        assert "ran with" in results(http)[-1], results(http)
        chat.end()
        lab.project = second
        http.replies += [
            ASK_TOOL,
            "Refused.",
            [call("read_range", path="app.py")],
            "Read.",
        ]
        chat = Chat(lab, cli, http, *options)
        assert chat("/recall")["pins"] == [] and len(chat("/sessions")["sessions"]) == 1
        (known,) = chat("/mcp")["servers"]
        chat(f"/mcp start probe {known['id']}")
        chat("/mcp load probe look")
        chat("Use the tool.")
        assert "requires /mcp allow" in results(http)[-1], results(http)
        chat("Read app.py.")
        assert "name = 'second'" in results(http)[-1], results(http)
        chat.end()
        # Another session of the same project: own pins and history.
        code, _, error, _ = agent(lab, cli, "pin Only here", session="other")
        assert code == 0, error
        assert pins(lab, cli) == [] and pins(lab, cli, "other") == ["Only here"]
        lab.project = first
        assert pins(lab, cli) == ["Only the first"]
        row["stores"] = len(list(lab.sessions.iterdir()))
        assert row["stores"] == 2 and not descendants()
        http.shutdown()


def branches(cli):
    with (
        check("T18 a check of one Git branch proves nothing on another") as row,
        Lab() as lab,
    ):
        lab.git("init", "-q", "-b", "main")
        (lab.home / ".gitconfig").write_text(
            "[user]\n\tname = Lab\n\temail = lab@example.org\n"
        )
        (lab.project / "test_app.py").write_text(
            "import unittest\nclass T(unittest.TestCase):\n    def test(self): pass\n"
        )
        lab.git("add", "-A")
        lab.git("commit", "-qm", "First")
        line = [
            str(cli),
            "agent",
            "check",
            "--check",
            "python",
            "--workspace",
            str(lab.project),
        ]
        assert lab.run(line)[0].returncode == 0

        def state():
            found = json.loads(agent(lab, cli, "status --json")[1])["data"]
            return found["result"], found["current"]

        row["main"] = state()
        assert row["main"] == ("check passed", True)
        lab.git("switch", "-qc", "feature")
        row["feature"] = state()
        assert row["feature"] == ("unverified", False)
        lab.git("switch", "-q", "main")
        row["main again"] = state()
        assert row["main again"] == ("check passed", True)
        # The same inside the session: a branch of the agent has its own evidence.
        assert agent(lab, cli, "fork other")[0] == 0
        assert agent(lab, cli, "pin Only on other")[0] == 0
        assert agent(lab, cli, "switch main")[0] == 0
        assert pins(lab, cli) == [] and state() == ("check passed", True)


def run(cli):
    for part in (cleanup, stopped_collection, locks, apart, branches):
        part(cli)
