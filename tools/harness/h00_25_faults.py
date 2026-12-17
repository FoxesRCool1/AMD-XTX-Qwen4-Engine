"""M41. Kill the switching CLI at each loopback and SQLite publication boundary."""

import json
import signal
import sqlite3
import sys
import time
from collections import Counter
from contextlib import closing
from pathlib import Path

import h00_25_verify as tests
from h00_lab import Lab, net


def crash(target, source, call, when, nth):
    with Lab() as lab:
        tests.invoke(lab, "pin", "Keep this marker.")
        tests.invoke(lab, "model-switch", str(source.server_port), "--apply")
        (path,) = lab.sessions.rglob("history.sqlite")
        rule = {
            "name": "crash",
            "calls": [call],
            "nth": nth,
            "when": when,
            "do": "kill",
        }
        if call != "connect":
            rule.update(path=f"{path.parent}/*", access="write")
        done, trace = lab.run(
            [tests.CLI, "agent", "model-switch", str(target.server_port), "--apply"],
            rules=[rule],
        )
        assert not net(trace, "external", "name")
        if not any(row["kind"] == "rule" for row in trace):
            assert not done.returncode, done.stderr
            return None
        assert done.returncode == -signal.SIGKILL, (call, when, nth, done)
        assert tests.invoke(lab, "migrate", "--dry-run")["open_effects"] == 0
        with closing(sqlite3.connect(path)) as db:
            assert db.execute("pragma integrity_check").fetchone() == ("ok",)
            selections = db.execute(
                "select seq,data from events where kind='model_switch' order by seq"
            ).fetchall()
            assert len(selections) in (1, 2)
            epoch, raw = selections[-1]
            assert db.execute("select head from heads").fetchall() == [(epoch,)]
            assert db.execute("select head from reports").fetchall() == [(epoch,)]
            winner = target if len(selections) == 2 else source
            assert json.loads(raw)["target"]["port"] == winner.server_port
        # A fresh process with no endpoint option has to reach only the winner.
        mark = [len(h.seen) for h in (source, target)]
        answer = tests.invoke(lab, "run", "Continue.")["answer"]
        assert answer == winner.identity
        assert "Keep this marker." in winner.render(winner.seen[-1])
        assert [
            len(h.seen) - n for h, n in zip((source, target), mark, strict=True)
        ] == [int(winner is source), int(winner is target)]
        return winner.identity


def main():
    start = time.monotonic()

    def echo(identity):
        def answer(request):
            return (
                "OK"
                if request["messages"][0]["content"] == "Reply with only OK."
                else identity
            )

        return answer

    counts = {}
    with (
        tests.worker(*([echo("A")] * 1000)) as source,
        tests.worker(*([echo("B")] * 1000)) as target,
    ):
        source.identity = "A"
        target.identity = "B"
        for call in ["connect", "pwrite64", "fdatasync", "ftruncate", "unlink"]:
            for when in ["enter", "exit"]:
                totals = Counter()
                for n in range(1, 151):
                    record = crash(target, source, call, when, n)
                    if record is None:
                        break
                    totals[record] += 1
                else:
                    raise AssertionError("unbounded crash sweep")
                if totals:
                    counts[f"{call}-{when}"] = totals
    assert counts["connect-enter"]["A"] >= 6
    assert counts["pwrite64-enter"]["A"] and counts["pwrite64-exit"]["B"]
    tests.proof(
        "M41",
        start,
        "crash",
        "SIGKILL at discovery, load, render, tokenization, validation and SQLite publication",
        counts,
        counts=counts,
    )


if __name__ == "__main__":
    tests.CLI = Path(sys.argv[1]).resolve()
    tests.BUILD = tests.sha(tests.CLI)
    main()
