"""T11 of todo/2026-12-16-h00.md: what a session, `/clear`, `storage` and `gc` say about space, checked by an own
count, and how a long session grows."""

import json
import pathlib
import time
from statistics import median

from h00_checks import check
from h00_effects_trust import Chat
from h00_lab import Lab
from h00_server import server
from h00_sessions import call
from h00_store_fixtures import place
from h00_store_upgrade import agent, collect, pins
from session_state import database, verified_pack_bytes

DB = "history.sqlite"


def counted(lab, cli, path):
    """Compares what `storage` says with an own count."""
    done, _ = lab.run([str(cli), "storage", "--json"])
    report = json.loads(done.stdout)
    files = [
        p for p in path.parent.parent.rglob("*") if p.is_file() and not p.is_symlink()
    ]
    files = {(s.st_dev, s.st_ino): s for s in (p.stat() for p in files)}.values()
    on_disk = sum(s.st_blocks * 512 for s in files)
    assert report["session_allocated_bytes"] == on_disk, (
        report["session_allocated_bytes"],
        on_disk,
    )
    rows = report["categories"]
    assert sum(r["files"] for r in rows.values()) == len(files), rows
    assert report["session_protected_bytes"] + report["reclaimable_bytes"] == on_disk
    assert all(
        r["protected_bytes"] + r["reclaimable_bytes"] == r["allocated_bytes"]
        for r in rows.values()
    )
    return report


def told(cli):
    with (
        check("T11 a new session, /clear, storage and gc say what stays where") as row,
        Lab() as lab,
    ):
        http = server(
            [[call("read_range", path="app.py")], "The secret word is heron."], []
        )
        (lab.project / "app.py").write_text("x = 1\n")
        chat = Chat(lab, cli, http)
        chat("Remember the heron.")
        cleared = chat("/clear")
        _, error = chat.end()
        http.shutdown()
        (path,) = lab.sessions.glob("*/default")
        row["start"] = error.replace(str(lab.root), "$ROOT").strip()
        assert str(path) in error and "unencrypted" in error, error
        row["clear"] = {
            k: str(v).replace(str(lab.root), "$ROOT") for k, v in cleared.items()
        }
        assert cleared["stored_in"] == str(path) and cleared["stored_bytes"] > 0
        assert "Nothing was deleted" in cleared["note"]

        def heron():
            return [
                p.name
                for p in path.rglob("*")
                if p.is_file() and b"heron" in p.read_bytes()
            ]

        assert heron(), "the promise that the text is still there"
        code, out, _ = collect(lab, cli)
        assert code == 0 and "keeps every instruction" in json.loads(out)["kept"]
        row["files with the text after gc --keep 1"] = len(heron())
        assert heron(), (
            "gc must not be described as a deletion, so this has to stay true"
        )
        counted(lab, cli, path)
        text = lab.run([str(cli), "storage"])[0].stdout
        assert (
            str(lab.sessions) in text and "history:" in text and "protected" in text
        ), text
        # The terminal hides the error output, so it shows the same notices itself.
        backup = place(lab, "v2", "older") / "history-v2.sqlite"
        # Terminal.until matches raw PTY bytes. Leave room for the notice
        # prefix so a long TMPDIR cannot wrap the path between cursor moves.
        width = max(200, len(bytes(backup)) + 64)
        http = server([], [])
        for name, words in (
            ("fresh", "new session fresh"),
            ("older", str(backup)),
        ):
            options = ["--port", str(http.server_port)]
            with lab.terminal(cli, *options, w=width, h=40, session=name) as term:
                term.until("Crimson")
                term.until(words)
                term.until("fixture")
        http.shutdown()
        # An upgrade shows up as a category of its own.
        place(lab, "v3", "old")
        assert agent(lab, cli, "pin New", session="old")[0] == 0
        report = counted(lab, cli, path)
        row["categories"] = {k: v["files"] for k, v in report["categories"].items()}
        assert row["categories"]["copies"] == 2


def verified_bytes(path):
    with database(path / DB) as db:
        assert db.execute("pragma quick_check").fetchall() == [("ok",)]
        return verified_pack_bytes(db, set())


def growth(cli, turns=1000):
    for kind in ("the same text", "another attachment each time"):
        with check(f"T11 {turns} turns with {kind}") as row, Lab() as lab:
            (lab.project / "app.py").write_text("x = 1\n")
            http = server(["The same answer."] * turns, [])
            # Without the observer, which would dominate the run time.
            chat = Chat(lab, cli, http, watched=False)
            sizes, start = {}, time.monotonic()
            samples = {}
            for number in range(1, turns + 1):
                begin = time.monotonic()
                if kind != "the same text":
                    note = lab.root / "note.md"
                    note.write_text(f"note {number}\n" + "line of text\n" * 200)
                    item = chat(f"/attach {note}")
                chat("The same question.")
                if kind != "the same text":
                    chat(f"/detach {item['id']}")
                if number <= 100 or number > turns - 100:
                    samples[number] = (time.monotonic() - begin) * 1000
                if number in (turns // 2, turns):
                    path = next(lab.sessions.glob("*/default"))
                    files = [p for p in path.rglob("*") if p.is_file()]
                    wal = (path / f"{DB}-wal").stat().st_size
                    status = pathlib.Path(f"/proc/{chat.proc.pid}/status").read_text()
                    memory = int(status.split("VmRSS:")[1].split()[0])
                    sizes[number] = [
                        sum(p.stat().st_size for p in files) - wal,
                        wal,
                        memory,
                    ]
            row["bytes, WAL, KiB of memory"] = sizes
            if turns == 1000:
                row["median ms ending at 100 and 1000"] = [
                    round(median(samples[i] for i in range(end - 19, end + 1)), 3)
                    for end in (100, 1000)
                ]
            row["run time"] = round(time.monotonic() - start, 1)
            chat.end()
            http.shutdown()
            (half, _, _), (full, wal, memory) = sizes.values()
            # Linear at most, a WAL that SQLite folds back, and no process that swells.
            assert full < 2.6 * half and wal < 8 << 20 and memory < 64 << 10, sizes
            report = counted(lab, cli, path)
            row["categories"] = {
                k: [v["files"], v["bytes"], v["allocated_bytes"]]
                for k, v in report["categories"].items()
            }
            logical = sum(values[1] for values in row["categories"].values())
            allocated = sum(values[2] for values in row["categories"].values())
            row["F32 allocated over logical"] = round(allocated / logical, 4)
            # T11 checks the counters, WAL, RAM and collection independently.
            # Keep a performance miss visible without dropping the GC checks below.
            row["F32"] = "PASS" if allocated <= 3 * logical else "FAIL"
            if turns == 1000:
                early, late = row["median ms ending at 100 and 1000"]
                row["F31 late over early"] = round(late / early, 4)
                row["F31"] = "PASS" if late <= 1.5 * early else "FAIL"
                with database(path / DB) as db:
                    spans = [
                        json.loads(data)["ms"]
                        for (data,) in db.execute(
                            "select data from round_timings order by seq"
                        )
                    ]
                assert len(spans) == turns
                row["round medians ms at 100 and 1000"] = {
                    field: [
                        round(median(t[field] for t in spans[end - 20 : end]), 3)
                        for end in (100, 1000)
                    ]
                    for field in spans[0]
                }
            before = verified_bytes(path)
            code, out, error = collect(lab, cli)
            assert code == 0, error
            gc = json.loads(out)
            row["unused bytes after gc --keep 1"] = gc["unused_bytes"]
            row["of which reusable inside SQLite"] = gc.get("reusable_bytes", 0)
            after = verified_bytes(path)
            row["verified pack bytes before and after gc"] = [before, after]
            assert before - after == gc.get("reusable_bytes", 0)
            assert gc["unused_bytes"] > 0 and pins(lab, cli) == []
