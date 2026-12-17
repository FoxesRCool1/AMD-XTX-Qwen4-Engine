"""T10. Refuse an unsafe replacement when a filesystem protection is missing."""

import contextlib
import hashlib

from h00_checks import Open, check
from h00_lab import Lab
from h00_work_apply import NEW, OLD, OTHER, PLACE, content, finish, rest, setup, start
from h00_work_project import create


def without_exchange(cli):
    """File systems that know neither nameless files nor an exchange, such as some network mounts."""
    # A nameless file is opened through the directory itself: the descriptor is the whole path.
    rules = [
        {"name": f"tmp{n}", "calls": ["openat"], "path": f"/proc/self/fd/{'?' * n}"}
        | {"access": "write", "do": "EOPNOTSUPP"}
        for n in (1, 2)
    ]
    rules += [PLACE | {"name": "swap", "calls": ["renameat2"], "do": "EINVAL"}]
    for name, new in (("app.py", NEW), ("added.py", "new = 1\n")):
        with check(f"T10 simple file system, {name}") as row, Lab() as lab:
            setup(lab, cli, [create("added.py", "new = 1\n")])
            code, said, events = finish(lab, start(lab, cli, name, rules))
            row["refused"] = [e["call"] for e in events if e.get("refused")]
            if not row["refused"]:
                raise Open("this build does not use these calls")
            if name == "app.py":
                assert "renameat2" in row["refused"]
                assert (
                    code
                    and "atomic exchange" in said
                    and content(lab.project / name) == OLD
                ), said
            else:
                assert code == 0 and content(lab.project / name) == new, said
            assert not rest(lab), rest(lab)
    with check("T10 simple file system, the file has changed") as row, Lab() as lab:
        setup(lab, cli)
        (lab.project / "app.py").write_text(OTHER)
        code, said, _ = finish(lab, start(lab, cli, rules=rules))
        row["message"] = said.strip()
        assert code and content(lab.project / "app.py") == OTHER and not rest(lab), said


def fallback_race(cli):
    with check("T10 no unchecked rename after a refused exchange") as row, Lab() as lab:
        setup(lab, cli)
        path = lab.project / "app.py"
        rules = [PLACE | {"name": "swap", "do": "EOPNOTSUPP"}, PLACE | {"do": "hold"}]
        proc = start(lab, cli, rules=rules)
        try:
            lab.wait(proc, "gate")
        except AssertionError:
            # Good builds never reach a second rename.
            assert proc.poll() is not None
        else:
            path.write_text(OTHER)
            lab.release(proc, "gate")
        code, said, events = finish(lab, proc)
        assert any(e.get("rule") == "swap" and e.get("refused") for e in events)
        row["fallback"] = any(e.get("rule") == "gate" for e in events)
        row["after"], row["exit"] = content(path), code
        assert (
            code and not row["fallback"] and content(path) == OLD and not rest(lab)
        ), said


def missing_guard(cli):
    for syscall, path in (("fcntl", "*/project/*"), ("flock", "*/project")):
        with check(f"T10 unavailable {syscall} protection") as row, Lab() as lab:
            setup(lab, cli)
            rule = {
                "calls": [syscall],
                "name": "unsupported",
                "path": path,
                "do": "EOPNOTSUPP",
                "keep": True,
            }
            file = lab.project / "app.py"
            editor = file.open("r+") if syscall == "fcntl" else contextlib.nullcontext()
            with editor as writer:
                code, said, events = finish(lab, start(lab, cli, rules=[rule]))
                if syscall == "fcntl":
                    writer.write(OTHER)
                    writer.truncate()
            assert any(
                e.get("rule") == "unsupported" and e.get("refused") for e in events
            )
            row["after"], row["exit"] = content(file), code
            assert content(file) == (OTHER if syscall == "fcntl" else OLD)
            assert code and "app.py" in said and not rest(lab), said


def foreign_part(cli):
    with check("T10 foreign .part survives named draft fallback") as row, Lab() as lab:
        setup(lab, cli)
        name = ".amd-agent-" + hashlib.sha256(b"app.py").hexdigest()[:12] + ".part"
        part = lab.project / name
        part.write_text(OTHER)
        rule = {
            "name": "tmp",
            "calls": ["openat"],
            "access": "write",
            "path": "/proc/self/fd/[0-9]*",
            "do": "EOPNOTSUPP",
        }
        code, said, events = finish(lab, start(lab, cli, rules=[rule]))
        assert any(e.get("rule") == "tmp" and e.get("refused") for e in events)
        row["exit"], row["kept"] = code, part.is_file()
        assert (
            code and content(part) == OTHER and content(lab.project / "app.py") == OLD
        ), said


PARTS = (without_exchange, fallback_race, missing_guard, foreign_part)
