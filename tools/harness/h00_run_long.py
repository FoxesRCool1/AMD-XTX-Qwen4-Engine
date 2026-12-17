"""T22 of todo/2026-12-16-h00.md: what many repetitions leave behind, in the client and on the card."""

import time

from h00_checks import check
from h00_lab import Lab, descendants
from h00_run_card import ROOM, freed, started, vram
from h00_run_idle import drain, plain, usage
from h00_run_stop import ESC, scene, stubborn, until
from h00_server import server
from h00_sessions import call


def filters(cli):
    """A Git filter of a trusted project that never ends. Git is stopped after 2 s, its child has to go too."""
    with (
        check("T14 T22 a hanging Git filter leaves nothing behind") as row,
        Lab() as lab,
    ):
        lab.repository()
        lab.git("switch", "-qc", "visible")
        lab.git("config", "filter.slow.clean", "sleep 302; cat")
        (lab.project / ".gitattributes").write_text("*.py filter=slow\n")
        http = server([], [])
        options = ["--port", str(http.server_port), "--trust-project"]

        def hanging():
            return [c for c in descendants().values() if c.startswith("sleep 302")]

        with plain(lab, cli, *options, w=160) as term:
            term.until("fixture")
            assert until(hanging, 5), "the filter never ran"
            seen = []
            for _ in range(40):
                drain(term, 0.5)
                seen.append(len(hanging()))
            row["most at once"] = max(seen)
            row["seconds with one"] = sum(map(bool, seen)) / 2
            # The branch is known, only the number of changed lines is not.
            row["branch shown"] = b"visible" in term.data
            assert max(seen) <= 1 and seen[-1] == 0, seen
            assert row["seconds with one"] <= 5 and row["branch shown"], row
        http.shutdown()
        assert until(lambda: not descendants(), 3), descendants()


def hundred(cli, times=100):
    """T22, the client side: processes, files, threads and memory after many stopped tests."""
    with (
        check(f"T22 one terminal, {times} tests stopped with Esc") as row,
        scene(cli, "test") as s,
        plain(s.lab, cli, *s.options, w=120, session="default") as term,
    ):
        s.http.replies[:] = [[call("run_check")]] * (times + 9)
        term.until("fixture")
        rows = []
        for i in range(times):
            term.send(f"Go {i}\r")
            s.busy()
            term.send(ESC)
            term.until("cancelled")
            assert until(lambda: not stubborn()), stubborn()
            drain(term, 0.02)
            if i + 1 in (10, times // 2, times):
                rows.append({"after": i + 1, **usage(term.proc.pid)})
        row["rows"] = rows
        row["left"] = [c for c in descendants().values() if str(cli) not in c]
        assert not row["left"], row["left"]
        for key in ("files", "threads"):
            assert rows[-1][key] <= rows[0][key], rows
        assert rows[-1]["rss KiB"] < rows[0]["rss KiB"] + 16384, rows


def aborts(srv, model, times):
    with (
        check(f"T22 {times} answers cut off by the client") as row,
        started(srv, model) as s,
    ):
        first = s.answer()
        rows, waits = [], []
        for i in range(times):
            link, reply = s.stream(1 + i % 7)
            reply.close()
            link.close()
            begun = time.monotonic()
            assert until(lambda: not s.health()["pending"], 10), s.health()
            waits.append(time.monotonic() - begun)
            if i + 1 in (10, times // 2, times):
                rows.append(s.memory(f"after {i + 1}"))
        row["free after ms, longest"] = round(max(waits) * 1000)
        row["memory"] = rows
        assert s.answer() == first
        for key in ("files", "threads"):
            assert rows[-1][key] <= rows[0][key], rows
        assert rows[-1]["Anonymous MiB"] <= rows[0]["Anonymous MiB"] + 64, rows
        assert rows[-1]["card MiB"] <= rows[0]["card MiB"] + ROOM, rows


def cycles(srv, model, times):
    with (
        check(f"T22 {times} times load, answer and release") as row,
        started(srv, model) as s,
    ):
        before = vram()
        rows, answers, loads, releases = [s.memory("not loaded")], set(), [], []
        for i in range(times):
            begun = time.monotonic()
            answers.add(s.answer())
            loads.append(time.monotonic() - begun)
            assert s.health()["loaded"]
            if i + 1 in (1, 10, times // 2, times):
                rows.append(s.memory(f"loaded, {i + 1}"))
            begun = time.monotonic()
            # Every third release through the sleep gate, and the next load right after it.
            paths = ("/sleep", "/resume") if i % 3 == 2 else ("/unload",)
            for path in paths:
                assert s.call(path, {})[0] == 200
            releases.append(time.monotonic() - begun)
            if i + 1 in (1, 10, times // 2, times):
                freed(s, before)
                time.sleep(1)
                rows.append(s.memory(f"released, {i + 1}"))
        row["answers"], row["memory"] = sorted(answers), rows
        for name, values in (("load and answer s", loads), ("release s", releases)):
            values.sort()
            row[name] = [round(values[len(values) // 2], 2), round(values[-1], 2)]
        assert len(answers) == 1, answers
        late, early = rows[-1], rows[4]
        for key in ("files", "threads"):
            assert late[key] <= early[key], (key, early, late)
        for key, room in (("Anonymous MiB", 64), ("card host memory MiB", 128)):
            assert late[key] <= early[key] + room, (key, early, late)


def soak(srv, model, minutes):
    """Idle, work, aborts and releases in turn. The numbers of the last hour must not grow."""
    with (
        check(f"T22 {minutes} minutes of idling, work and releases") as row,
        started(srv, model) as s,
    ):
        end = time.monotonic() + minutes * 60
        answer, rows, number = s.answer(), [], 0
        while time.monotonic() < end:
            number += 1
            calm = usage(s.proc.pid)
            time.sleep(min(240, max(1, end - time.monotonic())))
            after = usage(s.proc.pid)
            for i in range(5):
                link, reply = s.stream(1 + i)
                reply.close()
                link.close()
            assert until(lambda: not s.health()["pending"], 10), s.health()
            assert s.answer() == answer
            rows.append(s.memory(f"loaded, round {number}"))
            rows[-1]["idle cpu s"] = round(after["own cpu s"] - calm["own cpu s"], 2)
            if number % 3 == 0:
                assert s.call("/unload", {})[0] == 200
                time.sleep(30)
                assert s.answer() == answer
        row["rounds"], row["memory"] = number, rows
        first, last = rows[min(2, len(rows) - 1)], rows[-1]
        for key in ("files", "threads"):
            assert last[key] <= first[key], (first, last)
        for key, room in (("Anonymous MiB", 64), ("card MiB", ROOM)):
            assert last[key] <= first[key] + room, (key, first, last)


def run(cli):
    filters(cli)
    hundred(cli)


def card(srv, model, times):
    aborts(srv, model, times)
    cycles(srv, model, times)
