"""T12 and Q-T05 of todo/2026-12-16-h00.md: sessions of older clients, their upgrade and the way back."""

import json
import signal

from h00_checks import Open, check
from h00_lab import Lab, difference, manifest
from h00_store_fixtures import NAMES, place, rows

READS = ("status", "diff", "tree", "recall", "context", "gc", "btw Did you test it?")
RULES = [f"Rule {i} " + "x" * 60 for i in range(6)]
PINS = ["Keep the tests", *RULES]
# Every call that can change the store. `steps` counts each one up until it is no longer reached.
CALLS = (
    "openat",
    "pwrite64",
    "write",
    "fdatasync",
    "fsync",
    "ftruncate",
    "linkat",
    "renameat2",
    "unlink",
)


def agent(lab, cli, words, rules=(), session="default"):
    """One command under observation. Returns exit code, output, error output and events."""
    command, _, task = words.partition(" ")
    line = [str(cli), "agent", command, "--workspace", str(lab.project)]
    done, events = lab.run(
        [*line, "--session", session, *filter(None, [task])], rules=rules
    )
    return done.returncode, done.stdout, done.stderr, events


def pins(lab, cli, session="default"):
    code, out, error, _ = agent(lab, cli, "recall", session=session)
    assert code == 0, error
    return json.loads(out)["pins"]


def copies(path):
    return sorted(p for p in path.iterdir() if p.name.startswith("history-v"))


def parts(path):
    return [p.name for p in path.iterdir() if p.name.startswith(".amd-part")]


def version_of(name):
    return int(name[1])


def reading(cli, name):
    with check(f"T12 {name}: reading changes nothing") as row, Lab() as lab:
        path = place(lab, name)
        before = manifest(lab.root / "sessions")
        for words in READS:
            code, _, error, _ = agent(lab, cli, words)
            assert code == 0, (words, error)
            found = difference(before, manifest(lab.root / "sessions"))
            assert not found, (words, found)
        assert pins(lab, cli) == PINS
        row["version"] = rows(path / "history.sqlite")[0]
        assert row["version"] == version_of(name)


def writing(cli, name):
    with (
        check(f"T12 {name}: the first write keeps a copy and says where") as row,
        Lab() as lab,
    ):
        path = place(lab, name)
        version, events = rows(path / "history.sqlite")
        tree = json.loads(agent(lab, cli, "tree")[1])
        code, _, said, _ = agent(lab, cli, "pin After the upgrade")
        assert code == 0, said
        row["said"] = said.replace(str(lab.root), "$ROOT").splitlines()
        (copy,) = copies(path)
        assert str(copy) in said and f"format {version}" in said, said
        assert rows(copy) == (version, events), "the copy differs"
        row["copy"], row["mode"] = copy.name, oct(copy.stat().st_mode & 0o777)
        assert row["mode"] == "0o600" and copy.stat().st_nlink == 1
        new, after = rows(path / "history.sqlite")
        row["versions"] = [version, new]
        assert (
            new > version
            and after[: len(events)] == events
            and len(after) == len(events) + 1
        )
        assert pins(lab, cli) == [*PINS, "After the upgrade"]
        later = json.loads(agent(lab, cli, "tree")[1])
        assert [t["state"] for t in later[: len(tree)]] == [t["state"] for t in tree]
        code, _, said, _ = agent(lab, cli, "pin Once more")
        assert code == 0 and "history format" not in said and copies(path) == [copy], (
            said
        )
        assert not parts(path)


def back(cli, name, old):
    with (
        check(f"T12 {name}: the way back works with the client of that time") as row,
        Lab() as lab,
    ):
        client = old and old / name
        if not client or not client.exists():
            raise Open(f"no older client for {name}")
        path = place(lab, name)
        assert agent(lab, cli, "pin After the upgrade")[0] == 0
        before = manifest(path)
        code, _, said, _ = agent(lab, client, "pin Written by the old client")
        row["old client on the new format"] = said.strip()[-120:]
        assert code and ("newer history" in said or "Use a newer version" in said), said
        # It opens the file before it looks at the version, so only its side files may appear.
        changed = set(difference(before, manifest(path)))
        assert changed <= {"history.sqlite-wal", "history.sqlite-shm"}, changed
        # As the notice says.
        (copy,) = copies(path)
        (path / "history.sqlite").rename(path / "history-new.sqlite")
        (path / "history.sqlite").write_bytes(copy.read_bytes())
        assert pins(lab, client) == PINS
        code, _, said, _ = agent(lab, client, "pin Written by the old client")
        assert code == 0 and pins(lab, client) == [
            *PINS,
            "Written by the old client",
        ], said
        # And forward again: a second copy, because the first one is still somebody's way back.
        code, _, said, _ = agent(lab, cli, "pin Forward again")
        assert code == 0, said
        row["copies"] = [c.name for c in copies(path)]
        assert len(copies(path)) == 2 and pins(lab, cli)[-2:] == [
            "Written by the old client",
            "Forward again",
        ]


def steps(cli, name, do, judge):
    """Runs the first write once per reached call and lets `judge` look at what is left."""
    reached = {}
    for call in CALLS:
        for when in ("enter", "exit") if do == "kill" else ("enter",):
            number = 1
            while number < 400:
                with Lab() as lab:
                    path = place(lab, name)
                    before = rows(path / "history.sqlite")
                    rule = {
                        "name": "at",
                        "calls": [call],
                        "path": f"{path}/*",
                        "access": "write",
                    }
                    rule |= {
                        "nth": number,
                        "when": when,
                        "do": do,
                        "keep": do != "kill",
                    }
                    code, _, said, events = agent(lab, cli, "pin New", [rule])
                    if not any(e["kind"] == "rule" or e.get("rule") for e in events):
                        break
                    judge(lab, path, before, code, said, f"{call} {number} {when}")
                number += 1
            if number > 1:
                reached[f"{call} {when}"] = number - 1
    return reached


def verified_retry(lab, cli, path, before, at):
    """The retry imports once and keeps exactly one journal row per event."""
    code, _, error, _ = agent(lab, cli, "pin Later")
    assert code == 0, (at, error)
    db = path / "history.sqlite"
    current, events = rows(db)
    journal = rows(db, "journal")[1]
    assert current == 7 and events[: len(before[1])] == before[1], at
    assert [r[0] for r in journal] == [r[0] for r in events], at
    assert (
        sum(e[3] == "/pin" and json.loads(e[4]).get("value") == "New" for e in events)
        <= 1
    ), at


def interrupted(cli, name):
    def judge(lab, path, before, code, said, at):
        assert code == -signal.SIGKILL, (at, code, said)
        found = pins(lab, cli)
        assert found in (PINS, [*PINS, "New"]), (at, found)
        verified_retry(lab, cli, path, before, at)
        assert pins(lab, cli) == [*found, "Later"], at
        kept = [rows(c) for c in copies(path)]
        assert before in kept and not parts(path), (at, len(kept), parts(path))
        assert len(kept) == 1, (at, "more copies than one")

    with check(f"T12 {name}: killed at each step of the upgrade") as row:
        row["steps"] = steps(cli, name, "kill", judge)
        assert sum(row["steps"].values()) > 40, row["steps"]


def failing(cli, name):
    for error in ("ENOSPC", "EIO"):
        failed = []

        def judge(lab, path, before, code, said, at, failed=failed):
            if code == 0:
                # Not every call is needed, for example the truncation of a WAL at the end.
                assert pins(lab, cli)[-1] == "New", (at, said)
                return
            failed.append(
                said.replace(str(lab.root), "$ROOT").strip().splitlines()[-1][:300]
            )
            assert code > 0, (at, code)
            assert pins(lab, cli) in (PINS, [*PINS, "New"]), at
            verified_retry(lab, cli, path, before, at)
            assert before in [rows(c) for c in copies(path)] and not parts(path), at

        with check(f"T12 {name}: each step of the upgrade fails with {error}") as row:
            row["steps"] = steps(cli, name, error, judge)
            row["messages"] = sorted(set(failed))
            assert failed and all("$ROOT" in m or "not changed" in m for m in failed), (
                row["messages"]
            )


def collected(cli):
    """Collection after an upgrade: the copy is only a way back while its objects exist."""
    name = "v4-pins"
    with (
        check("T11 collection keeps what the copy needs, and says how much") as row,
        Lab() as lab,
    ):
        path = place(lab, name)
        _, events = rows(path / "history.sqlite")
        assert agent(lab, cli, "pin New")[0] == 0
        code, out, error, _ = agent(lab, cli, "gc --keep 1")
        assert code, "gc takes its options separately"
        code, out, error = collect(lab, cli)
        assert code == 0, error
        report = json.loads(out)
        row |= {
            k: report[k]
            for k in ("expired_projections", "unused_objects", "bytes_only_in_copies")
        }
        assert (
            report["expired_projections"] > 5 and report["bytes_only_in_copies"] > 0
        ), report
        (copy,) = copies(path)
        (path / "history.sqlite").rename(path / "history-new.sqlite")
        (path / "history.sqlite").write_bytes(copy.read_bytes())
        for seq in [e[0] for e in events if e[6]]:
            code, _, error, _ = agent(lab, cli, f"recall {seq}")
            assert code == 0, (seq, error)
        # Without the copy the same collection frees the space.
        (path / "history.sqlite").unlink()
        (path / "history-new.sqlite").rename(path / "history.sqlite")
        copy.unlink()
        freed = json.loads(collect(lab, cli)[1])
        row["freed without the copy"] = freed["unused_bytes"]
        assert freed["unused_bytes"] >= report["bytes_only_in_copies"]
        assert pins(lab, cli)[-1] == "New"
    with (
        check("T11 an unreadable copy stops collection before it deletes") as row,
        Lab() as lab,
    ):
        path = place(lab, name)
        assert agent(lab, cli, "pin New")[0] == 0
        (copy,) = copies(path)
        copy.write_bytes(b"x" * 4096 + copy.read_bytes()[4096:])
        before = manifest(path)
        code, _, error = collect(lab, cli)
        row["message"] = error.replace(str(lab.root), "$ROOT").strip()
        assert (
            code and copy.name in error and "history.sqlite is damaged" not in error
        ), error
        found = difference(before, manifest(path))
        assert not found, found


def collect(lab, cli, *options, rules=()):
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
    done, _ = lab.run([*line, *options], rules=rules)
    return done.returncode, done.stdout, done.stderr


def run(cli, old):
    for name in NAMES:
        reading(cli, name)
        writing(cli, name)
        back(cli, name, old)
    for name in ("v2", "v4-pins", "v5", "v6"):
        interrupted(cli, name)
        failing(cli, name)
    collected(cli)
