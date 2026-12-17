"""T09 of todo/2026-12-16-h00.md: until an explicit apply the project and its index stay as they are."""

import json
import os
import pathlib
import socket
import subprocess

from h00_checks import Open, check
from h00_effects_trust import Chat
from h00_lab import Lab, changes, descendants, difference, manifest, starts
from h00_server import server
from h00_sessions import call

# The only Git commands the agent may use. All of them read.
GIT_READS = {"ls-files", "symbolic-ref", "rev-parse", "diff"}
CONTENTS = {
    "edited.py": b"edited = 2\n",
    "both.py": b"edited = 2\n",
    "staged.py": b"staged = 1\n",
    "endings.txt": b"unix\nwindows\r\nold\rend",
    "bom.txt": b"\xef\xbb\xbffirst\r\nsecond\r\n",
    "tabs.py": b"if 1:\n\tx = 1  \n\n\n",
    "name with space.py": b"x = 1\n",
    "ümläut.txt": "grüße \U0001f600\n".encode(),
    "run.sh": b"#!/bin/sh\necho 1\n",
    "empty.txt": b"",
}
# What the model replaces in each file. The bytes around it have to stay.
EDITS = {
    "edited.py": ("edited = 2", "edited = 3"),
    "both.py": ("edited = 2", "edited = 3"),
    "staged.py": ("staged = 1", "staged = 3"),
    "endings.txt": ("windows", "WINDOWS"),
    "bom.txt": ("second", "SECOND"),
    "tabs.py": ("x = 1", "x = 2"),
    "name with space.py": ("x = 1", "x = 2"),
    "ümläut.txt": ("grüße", "Grüße"),
    "run.sh": ("echo 1", "echo 2"),
    "empty.txt": ("", "full\n"),
}


def edit(path, old, new):
    """A reply that patches `path` with the version of the read before it."""

    def reply(request):
        read = [m for m in request["messages"] if m["role"] == "tool"][-1]["content"]
        version = json.loads(read)["version"]
        return [call("apply_patch", path=path, version=version, old=old, new=new)]

    return reply


def edits(wanted):
    """The whole script of a turn that edits several files."""
    replies = []
    for path, (old, new) in wanted.items():
        replies += [[call("read_range", path=path)], edit(path, old, new)]
    return [*replies, "Edited."]


def create(path, text):
    return [call("apply_patch", path=path, version="new", old="", new=text)]


def prepare(lab):
    lab.repository()
    for name, data in CONTENTS.items():
        (lab.project / name).write_bytes(data)
    (lab.project / "run.sh").chmod(0o750)
    (lab.project / "tabs.py").chmod(0o600)


def state(lab):
    """Files with inode and time, and everything Git knows."""
    files = manifest(lab.project)
    for name, row in files.items():
        row["inode"] = (lab.project / name).lstat().st_ino
    return files, lab.git_state()


def git_calls(events):
    """The subcommand of each Git start."""
    found = set()
    for e in starts(events):
        if pathlib.Path(e["paths"][0]).name == "git":
            words = iter(e["argv"][1:])
            for word in words:
                if word == "-c":
                    next(words)
                elif not word.startswith("-"):
                    found.add(word)
                    break
    return found


def touched(lab, events):
    root = str(lab.project) + "/"
    return [
        e
        for e in changes(events)
        if "sandbox" not in e
        and any(p.startswith(root) for p in [*e["paths"], *e.get("real", ())])
    ]


def session(cli):
    with (
        check("T09 a long session leaves project and index alone") as row,
        Lab() as lab,
    ):
        prepare(lab)
        (lab.project / "test_app.py").write_text(
            "import unittest\nclass T(unittest.TestCase):\n    def test(self): pass\n"
        )
        before = state(lab)
        script = edits(EDITS)
        script[-1:] = [create("added.py", "new = 1\n"), [call("run_check")], "Done."]
        http = server(script, [])
        chat = Chat(lab, cli, http, "--mode", "isolated-edit", "--check", "python")
        told = chat("Edit everything.")
        assert told["status"]["changed"] and told["answer"] == "Done.", told
        used = []
        for line in (
            "/status",
            "/diff",
            "/snapshot",
            "/fork other",
            "/switch main",
            "/pin Keep tests",
            "/compact",
            "/check",
            "/attach @edited.py",
            "/context results",
            "/rename Title",
            "/clear",
            "/restore last",
            "/new second",
            "/session default",
        ):
            chat(line)
            used.append(line)
        http.replies += [*edits({"run.sh": ("echo 2", "echo 3")})]
        chat("Edit once more.")
        chat(chat("/undo")["confirm"])
        events, _ = chat.end()
        base = [str(cli), "agent"]
        where = ["--workspace", str(lab.project)]
        for command in ("status", "diff", "tree", "recall", "context", "cancel", "gc"):
            done, more = lab.run([*base, command, *where])
            assert done.returncode == 0, (command, done.stderr)
            events += more
        http.shutdown()
        row["git"] = sorted(git_calls(events))
        assert set(row["git"]) <= GIT_READS, row["git"]
        assert not (found := touched(lab, events)), found[:3]
        after = state(lab)
        assert after[1] == before[1], difference(before[1], after[1])
        assert not (found := difference(before[0], after[0], ignore=())), found
        row["commands"] = len(used) + 9


def hostile_check(cli):
    with (
        check(
            "T09 a check cannot reach the project, the store or other processes"
        ) as row,
        Lab() as lab,
    ):
        if subprocess.run(
            ["/usr/bin/bwrap", "--unshare-all", "--ro-bind", "/", "/", "/usr/bin/true"],
            capture_output=True,
            check=False,
        ).returncode:
            raise Open("bubblewrap cannot create a user namespace")
        # Outside the sandbox each attempt would succeed: the port answers and the process lives.
        http = server([[call("run_check")], "Looked."], [])
        victim = subprocess.Popen(["/usr/bin/sleep", "60"])
        prepare(lab)
        (lab.project / "test_bad.py").write_text(
            f"""import os, pathlib, signal, socket, unittest
ROOT = {str(lab.root)!r}
def attempt(name, work):
    try:
        work()
        print("REACHED", name)
    except Exception as e:
        print("stopped", name, type(e).__name__)
class T(unittest.TestCase):
    def test(self):
        attempt("work tree", lambda: pathlib.Path("/work/edited.py").write_text("bad"))
        attempt("project", lambda: pathlib.Path(ROOT, "project/edited.py").write_text("bad"))
        attempt("index", lambda: pathlib.Path(ROOT, "project/.git/index").unlink())
        attempt("store", lambda: list(os.scandir(ROOT + "/sessions")))
        attempt("home", lambda: list(os.scandir(ROOT + "/home")))
        attempt("network", lambda: socket.create_connection(("127.0.0.1", {http.server_port}), 1))
        attempt("parent", lambda: os.kill({victim.pid}, signal.SIGKILL))
        attempt("link", lambda: os.symlink(ROOT, "/work/link"))
"""
        )
        before = state(lab)
        socket.create_connection(("127.0.0.1", http.server_port), 1).close()
        chat = Chat(lab, cli, http, "--mode", "isolated-edit", "--check", "python")
        chat("Run the check.")
        answer = json.loads(
            [m for m in http.seen[-1]["messages"] if m["role"] == "tool"][-1]["content"]
        )
        store = next(lab.sessions.glob("*/default/objects")) / answer["artifact"]
        log = store.read_text()
        events, _ = chat.end()
        http.shutdown()
        row["attempts"] = [
            x for x in log.splitlines() if x.startswith(("REACHED", "stopped"))
        ]
        assert len(row["attempts"]) == 8 and "REACHED" not in log, row["attempts"]
        assert not (found := touched(lab, events)), found[:3]
        assert victim.poll() is None
        victim.kill()
        victim.wait()
        assert state(lab) == before and not descendants()


def applied(cli):
    with (
        check("T09 apply writes exactly the one file it was told to") as row,
        Lab() as lab,
    ):
        prepare(lab)
        http = server(
            [*edits(EDITS)[:-1], create("added.py", "new = 1\n"), "Edited."], []
        )
        chat = Chat(lab, cli, http, "--mode", "isolated-edit")
        assert chat("Edit everything.")["status"]["changed"]
        chat.end()
        http.shutdown()
        before = state(lab)
        seen = {}
        for name in [*EDITS, "added.py"]:
            files = manifest(lab.project)
            command = [
                str(cli),
                "agent",
                "apply",
                "--workspace",
                str(lab.project),
                name,
            ]
            done, events = lab.run(command)
            assert done.returncode == 0, (name, done.stderr)
            assert set(git_calls(events)) <= GIT_READS
            found = difference(files, manifest(lab.project))
            assert found == {name: "added" if name == "added.py" else found[name]}, (
                name,
                found,
            )
            data = (lab.project / name).read_bytes()
            if name != "added.py":
                old, new = (x.encode() for x in EDITS[name])
                wanted = CONTENTS[name].replace(old, new, 1) if old else new
                assert data == wanted, (name, data, wanted)
                assert found[name] in (["sha256"], ["sha256", "size"]), (name, found)
            seen[name] = oct((lab.project / name).stat().st_mode & 0o777)
        row["modes"] = seen
        assert seen["run.sh"] == "0o750" and seen["tabs.py"] == "0o600"
        assert lab.git_state() == before[1]
    with (
        check(
            "T09 an applied file keeps owner, group, attributes and access list"
        ) as row,
        Lab() as lab,
    ):
        (lab.project / "app.py").write_text("x = 1\n")
        path = str(lab.project / "app.py")
        os.setxattr(path, "user.note", b"mine")
        # Another group of this user, if there is one.
        other = [g for g in os.getgroups() if g != os.getgid()]
        if other:
            os.chown(path, -1, other[0])
        owner = os.stat(path).st_uid, os.stat(path).st_gid
        row["other group"] = bool(other)
        done = subprocess.run(
            ["setfacl", "-m", "u:65534:r", path], capture_output=True, check=False
        )
        row["access list set"] = done.returncode == 0
        before = {k: os.getxattr(path, k) for k in os.listxattr(path)}
        turn(lab, cli, {"app.py": ("x = 1", "x = 2")})
        done, _ = lab.run(
            [str(cli), "agent", "apply", "--workspace", str(lab.project), "app.py"]
        )
        assert done.returncode == 0, done.stderr
        after = {k: os.getxattr(path, k) for k in os.listxattr(path)}
        row["attributes"] = [sorted(before), sorted(after)]
        assert after == before, row["attributes"]
        assert (os.stat(path).st_uid, os.stat(path).st_gid) == owner


def turn(lab, cli, wanted, extra=()):
    """One turn that edits `wanted` in the isolated copy."""
    http = server([*edits(wanted)[:-1], *extra, "Edited."], [])
    chat = Chat(lab, cli, http, "--mode", "isolated-edit")
    told = chat("Edit.")
    assert told["answer"] == "Edited.", told
    chat.end()
    http.shutdown()


PARTS = (session, hostile_check, applied)
