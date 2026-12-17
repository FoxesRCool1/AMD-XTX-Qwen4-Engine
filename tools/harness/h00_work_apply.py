"""T10 of todo/2026-12-16-h00.md: another editor, a crash or an error in the middle of `agent apply`."""

import fnmatch
import os
import signal
import subprocess

from h00_checks import check
from h00_effects_trust import Chat
from h00_lab import Lab, read
from h00_server import server
from h00_work_project import create, edits, turn

OLD, NEW, OTHER = "x = 1\n", "x = 2\n", "x = 'other editor'\n"
# Every call that can put the new version in place, whatever the build state uses.
PLACE = {
    "name": "gate",
    "calls": ["rename", "renameat", "renameat2"],
    "path": "*/app.py",
}
LINK = {"name": "gate", "calls": ["link", "linkat", "renameat2"], "path": "*/added.py"}


def start(lab, cli, name="app.py", rules=(), session="default"):
    command = [str(cli), "agent", "apply", "--workspace", str(lab.project)]
    pipe = subprocess.PIPE
    return lab.start(
        [*command, "--session", session, name],
        rules,
        stdout=pipe,
        stderr=pipe,
        text=True,
    )


def finish(lab, proc):
    out, error = proc.communicate(timeout=30)
    return proc.returncode, out + error, read(lab.log(proc))


def setup(lab, cli, extra=()):
    (lab.project / "app.py").write_text(OLD)
    turn(lab, cli, {"app.py": ("x = 1", "x = 2")}, extra)


def rest(lab):
    """Files in the project that neither the user nor the session put there."""
    return sorted(
        p.name for p in lab.project.iterdir() if p.name not in ("app.py", "added.py")
    )


def in_place(path):
    path.write_text(OTHER)


def by_rename(path):
    part = path.with_name("editor.tmp")
    part.write_text(OTHER)
    part.rename(path)


def same_size_and_time(path):
    s = path.stat()
    path.write_text("y = 7\n")
    os.utime(path, ns=(s.st_atime_ns, s.st_mtime_ns))


def removed(path):
    path.unlink()


def linked(path):
    path.unlink()
    path.symlink_to("/etc/hostname")


def second_name(path):
    os.link(path, path.parent.parent / "second-name")


def folder(path):
    path.unlink()
    path.mkdir()


def content(path):
    if path.is_symlink():
        return f"link to {os.readlink(path)}"
    if path.is_dir():
        return "folder"
    return path.read_text() if path.exists() else None


SAVES = {
    "saves in place": in_place,
    "saves by rename": by_rename,
    "saves with the same size and time": same_size_and_time,
    "deletes the file": removed,
    "replaces it with a link": linked,
    "replaces it with a directory": folder,
    "gives the file a second name": second_name,
}


def conflicts(cli):
    for when in ("after the preview", "while apply replaces the file"):
        for name, save in SAVES.items():
            with check(f"T10 another editor {name}, {when}") as row, Lab() as lab:
                setup(lab, cli)
                path = lab.project / "app.py"
                if when == "after the preview":
                    save(path)
                    foreign = content(path)
                    proc = start(lab, cli)
                else:
                    proc = start(lab, cli, rules=[PLACE | {"do": "hold"}])
                    lab.wait(proc, "gate")
                    save(path)
                    foreign = content(path)
                    lab.release(proc, "gate")
                code, said, _ = finish(lab, proc)
                row["message"], row["after"], row["left"] = (
                    said.strip(),
                    content(path),
                    rest(lab),
                )
                assert content(path) == foreign, (content(path), said)
                assert code and "app.py" in said, (code, said)
                assert not rest(lab), rest(lab)
                # The session knows that nothing is open and can go on.
                done, _ = lab.run(
                    [str(cli), "agent", "status", "--workspace", str(lab.project)]
                )
                assert '"pending": null' in done.stdout, done.stdout + done.stderr


def open_editor(cli):
    """An editor that writes through a descriptor it opened before."""
    with check("T10 another editor has the file open for writing") as row, Lab() as lab:
        setup(lab, cli)
        path = lab.project / "app.py"
        with path.open("r+") as editor:
            code, said, _ = finish(lab, start(lab, cli))
            row["exit"], row["message"] = code, said.strip()
            editor.write(OTHER)
            editor.truncate()
        row["after"], row["left"] = content(path), rest(lab)
        assert content(path) == OTHER or OTHER in [
            (lab.project / n).read_text() for n in rest(lab)
        ], "the change of the editor is gone"
        assert code and "app.py" in said, (code, said)
    with (
        check("T10 a program that only reads the file does not stop apply") as row,
        Lab() as lab,
    ):
        setup(lab, cli)
        with (lab.project / "app.py").open() as reader:
            code, said, _ = finish(lab, start(lab, cli))
            row["message"] = said.strip()
            assert code == 0 and content(lab.project / "app.py") == NEW, said
            assert reader.read() == OLD and not rest(lab)


def new_file(cli):
    for when in ("before apply", "while apply creates the file"):
        with check(f"T10 a file with the new name appears {when}") as row, Lab() as lab:
            setup(lab, cli, [create("added.py", "new = 1\n")])
            path = lab.project / "added.py"
            if when == "before apply":
                path.write_text(OTHER)
                proc = start(lab, cli, "added.py")
            else:
                proc = start(lab, cli, "added.py", [LINK | {"do": "hold"}])
                lab.wait(proc, "gate")
                path.write_text(OTHER)
                lab.release(proc, "gate")
            code, said, _ = finish(lab, proc)
            row["message"] = said.strip()
            assert content(path) == OTHER and code and "added.py" in said, (code, said)
            assert not rest(lab), rest(lab)


# Paths of the same file look different to the observer: through a descriptor of its directory, or by name.
WAYS = ("/proc/self/fd/*", "*/project*")


def names(event, when):
    return [*event.get("paths", ()), *(event.get("real", ()) if when == "exit" else ())]


def steps(lab, cli, name):
    """(call, path pattern, number, when) of every change in a successful apply. Writes and syncs are too
    frequent for the log, so `crashes` counts those up until one is no longer reached."""
    code, said, events = finish(lab, start(lab, cli, name))
    assert code == 0, said
    found = []
    for when in ("enter", "exit"):
        counts = {}
        for e in events:
            if e["kind"] != "file" or e["access"] != "write":
                continue
            for way in WAYS:
                if any(fnmatch.fnmatchcase(n, way) for n in names(e, when)):
                    counts[e["call"], way] = counts.get((e["call"], way), 0) + 1
                    found.append((e["call"], way, counts[e["call"], way], when))
                    break
    return found


def killed(cli, name, old, new, step):
    """Returns False if the program never got to this step."""
    call_name, way, nth, when = step
    rule = {"name": "gate", "calls": [call_name], "path": way, "access": "write"}
    rule |= {"nth": nth, "when": when, "do": "kill"}
    with Lab() as lab:
        setup(lab, cli, [create("added.py", "new = 1\n")])
        code, _, _ = finish(lab, start(lab, cli, name, [rule]))
        if code == 0:
            return False
        with check(f"T10 killed at {call_name} {nth} {way}, {when}, {name}") as row:
            assert code == -signal.SIGKILL, code
            path = lab.project / name
            row["after"], row["left"] = content(path), rest(lab)
            assert content(path) in (old, new), content(path)
            # The way back: status names the open step, restore closes it, apply finishes the work.
            where = ["--workspace", str(lab.project)]
            done, _ = lab.run([str(cli), "agent", "status", *where])
            assert f"apply-{name}" in done.stdout, done.stdout + done.stderr
            done, _ = lab.run([str(cli), "agent", "restore", *where, "last"])
            assert done.returncode == 0, done.stderr
            code, said, _ = finish(lab, start(lab, cli, name))
            row["second apply"] = said.strip()[-200:]
            assert code == 0 and content(path) == new, (code, said)
            assert not rest(lab), (rest(lab), "left in the project")
    return True


def crashes(cli):
    for name, old, new in (("app.py", OLD, NEW), ("added.py", None, "new = 1\n")):
        with Lab() as lab:
            setup(lab, cli, [create("added.py", "new = 1\n")])
            planned = steps(lab, cli, name)
        reached = [killed(cli, name, old, new, step) for step in planned]
        with check(f"T10 every step of apply was interrupted, {name}") as row:
            row["steps"] = [" ".join(map(str, s)) for s in planned]
            assert planned and all(reached), list(zip(planned, reached, strict=True))
        for call_name in ("write", "fsync"):
            for when in ("enter", "exit"):
                number = 1
                while killed(
                    cli, name, old, new, (call_name, "*/project*", number, when)
                ):
                    number += 1
                assert number > 1, call_name


def two_saves(cli):
    """The editor saves again while its first version goes back. Both have to exist afterwards."""
    with (
        check("T10 another editor saves twice while apply replaces the file") as row,
        Lab() as lab,
    ):
        setup(lab, cli)
        path = lab.project / "app.py"
        # A call that meets the first rule is not counted for the second.
        gates = [PLACE | {"do": "hold", "name": f"gate{n}"} for n in (1, 2)]
        proc = start(lab, cli, rules=gates)
        lab.wait(proc, "gate1")
        path.write_text("first\n")
        lab.release(proc, "gate1")
        lab.wait(proc, "gate2")
        path.write_text("second\n")
        lab.release(proc, "gate2")
        code, said, _ = finish(lab, proc)
        row["message"] = said.strip()
        (kept,) = rest(lab)
        found = {content(path), content(lab.project / kept)}
        assert code and found == {"first\n", "second\n"} and kept in said, (found, said)
        code, said, _ = finish(lab, start(lab, cli))
        row["next apply"] = said.strip()
        assert code and kept in said, said
        assert {content(path), content(lab.project / kept)} == found


def errors(cli):
    cases = [
        ("the disk is full", ["write"], "ENOSPC", "*/project*"),
        ("the data cannot be synced", ["fsync"], "EIO", "*/project*"),
        ("the file cannot be replaced", PLACE["calls"], "EACCES", "*/app.py"),
        (
            "the temporary file cannot be created",
            ["openat"],
            "EROFS",
            "/proc/self/fd/*",
        ),
    ]
    for name, calls, error, path in cases:
        with check(f"T10 {name}") as row, Lab() as lab:
            setup(lab, cli)
            rule = {
                "name": "gate",
                "calls": calls,
                "path": path,
                "do": error,
                "keep": True,
            }
            rule["access"] = "write"
            code, said, _ = finish(lab, start(lab, cli, rules=[rule]))
            row["message"] = said.strip()
            assert code and content(lab.project / "app.py") == OLD, (code, said)
            assert "app.py" in said, said
            assert not rest(lab), rest(lab)
            code, said, _ = finish(lab, start(lab, cli))
            assert code == 0 and content(lab.project / "app.py") == NEW, said
    # The last writes to the store belong to the record of the finished apply.
    reached = []
    for nth in range(1, 60):
        with Lab() as lab:
            setup(lab, cli)
            rule = {"name": "full", "calls": ["pwrite64"], "path": "*/history.sqlite*"}
            rule |= {"do": "ENOSPC", "nth": nth, "keep": True}
            code, said, _ = finish(lab, start(lab, cli, rules=[rule]))
            if code == 0:
                break
            reached.append((content(lab.project / "app.py"), said.strip()))
    with check("T10 the store fails before or after the file is in place") as row:
        row["messages"] = sorted({f"{text!r}: {said}" for text, said in reached})
        assert {text for text, _ in reached} == {OLD, NEW}, row["messages"]
        silent = [
            said
            for text, said in reached
            if text == NEW and "app.py was written" not in said
        ]
        assert not silent, silent


def twice(cli):
    with check("T10 two sessions apply the same file at once") as row, Lab() as lab:
        (lab.project / "app.py").write_text(OLD)
        for session, value in (("one", "x = 2"), ("two", "x = 3")):
            http = server(edits({"app.py": ("x = 1", value)}), [])
            chat = Chat(lab, cli, http, "--mode", "isolated-edit", "--session", session)
            chat("Edit.")
            chat.end()
            http.shutdown()
        first = start(lab, cli, rules=[PLACE | {"do": "hold"}], session="one")
        lab.wait(first, "gate")
        two, told, _ = finish(lab, start(lab, cli, session="two"))
        lab.release(first, "gate")
        one, said, _ = finish(lab, first)
        row["one"], row["two"] = said.strip(), told.strip()
        assert sorted((one != 0, two != 0)) == [False, True], "both report success"
        assert content(lab.project / "app.py") == ("x = 2\n" if one == 0 else "x = 3\n")
        assert not rest(lab)


PARTS = (
    conflicts,
    open_editor,
    new_file,
    two_saves,
    crashes,
    errors,
    twice,
)
