"""Observe the restricted default CLI with private local Git repositories only."""

import argparse
import json
import sqlite3
import time
from contextlib import closing
from pathlib import Path

from h00_effects_trust import BWRAP
from h00_lab import Lab, descendants, manifest, net, read, starts
from h00_live_safety import Client, plan, scene
from h00_server import Hold, server
from h00_sessions import call


def observed_queries(lab, before, events):
    assert (lab.git_state(), manifest(lab.project)) == before
    assert not net(events, "external", "name")
    git = [e["argv"] for e in starts(events) if Path(e["argv"][0]).name == "git"]
    # Require a positive observer control and allow only the known read-only queries.
    prefix = [
        "/usr/bin/git",
        "--no-optional-locks",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.hooksPath=/dev/null",
    ]
    allowed = [
        prefix + ["ls-files", "-co", "--exclude-standard", "-z"],
        prefix + ["symbolic-ref", "-q", "--short", "HEAD"],
        prefix + ["rev-parse", "--verify", "HEAD"],
        prefix + ["rev-parse", "--short", "HEAD"],
    ]
    assert git and all(args in allowed for args in git), git
    return [args[len(prefix) :] for args in git]


def check(cli):
    first = Hold("Initial answer.")
    with Lab() as lab, server([first, "Explanation."], []) as http:
        lab.repository()
        lab.env["AMD_H20_LIVE"] = "rules"
        before = lab.git_state(), manifest(lab.project)
        refused = [
            "/append Push danach auch noch",
            "/queue git -C . push origin main",
            "/steer Merge feature into develop",
            "/before 1 Review the diff; git commit -am X",
            "/append git tag v1.2",
            "/queue Create a release",
            "/append Bei Fehler einmal reparieren",
            "/queue Repair once if red",
            "/steer Retry on failure",
            "/before 1 If the tests fail, fix them",
        ]
        times = []
        try:
            with lab.terminal(
                cli, "--port", str(http.server_port), w=164, h=36
            ) as term:
                term.until("Ready", 8)
                term.send("Inspect the repository.\r")
                assert first.entered.wait(8)
                with closing(
                    sqlite3.connect(next(lab.sessions.rglob("history.sqlite")))
                ) as db:
                    term.send("/append Explain git push.\r")
                    term.until("#1 Append step 1 saved")
                    saved = plan(db)
                    assert saved["steps"][1]["phase"] == "pending"
                    for number, request in enumerate(refused, 2):
                        start = time.monotonic()
                        term.send(request + "\r")
                        term.until(f"#{number} ")
                        term.until("No step saved.")
                        times.append((time.monotonic() - start) * 1000)
                        assert plan(db) == saved and len(http.seen) == 1, request
                    first.release.set()
                    term.until("Step 1 Completed", 8)
                    assert len(http.seen) == 2 and "Explain git push." in str(
                        http.seen[1]["messages"][-1]
                    )
                    assert [s["phase"] for s in plan(db)["steps"]] == [
                        "completed",
                        "completed",
                    ]
                    assert (
                        db.execute(
                            "select count(*) from events where kind='tool_start'"
                        ).fetchone()[0]
                        == 0
                    )
            events = read(lab.log(term.proc))
        finally:
            first.release.set()
            http.shutdown()
        queries = observed_queries(lab, before, events)
        print(
            json.dumps(
                {
                    "refused": refused,
                    "receipt_ms": [round(t, 2) for t in times],
                    "git_queries": queries,
                    "mutating_git_calls": 0,
                    "external_connections": 0,
                    "workspace_unchanged": True,
                    "remote_unchanged": True,
                    "explanations": 1,
                }
            )
        )


def interrupted(cli, fault):
    first = Hold([call("run_check")])
    with Lab() as lab, server([first, "Looks good."], []) as http:
        lab.repository()
        lab.env["AMD_H20_LIVE"] = "rules"
        (lab.project / "test_slow.py").write_text(
            "import time, unittest\nclass Case(unittest.TestCase):\n"
            "    def test_slow(self): time.sleep(90)\n"
        )
        before = lab.git_state(), manifest(lab.project)
        cancelled = fault == "cancel"
        options = ["--close-turns", "--seconds", "4"] if fault == "timeout" else []
        try:
            with lab.terminal(
                cli,
                "--check",
                "python",
                "--port",
                str(http.server_port),
                *options,
                rules=[BWRAP] if fault == "missing" else [],
                w=164,
                h=36,
            ) as term:
                term.until("Ready", 8)
                term.send("Test the repository.\r")
                assert first.entered.wait(8)
                term.send("/append Report the result.\r")
                term.until("#1 Append step 1 saved")
                for command in ["/queue Repair once if red", "/append git push"]:
                    term.send(command + "\r")
                    term.until("No step saved.")
                first.release.set()
                if cancelled:
                    end = time.monotonic() + 6
                    while not any(
                        line.startswith("/usr/bin/python3 -B") and "unittest" in line
                        for line in descendants(term.proc.pid).values()
                    ):
                        assert time.monotonic() < end
                        time.sleep(0.02)
                    term.send("/stop\r")
                    term.until("Dispatch locked")
                term.until("Step 0 Cancelled" if cancelled else "Step 0 Failed", 10)
            events = read(lab.log(term.proc))
        finally:
            first.release.set()
            http.shutdown()
        queries = observed_queries(lab, before, events)
        launched = [
            e
            for e in starts(events)
            if "unittest" in e["argv"] and e["argv"][0].endswith("python3")
        ]
        assert len(launched) == (0 if fault == "missing" else 1), launched
        if fault == "missing":
            assert any(e.get("rule") == "no-bwrap" for e in events)
        with closing(sqlite3.connect(next(lab.sessions.rglob("history.sqlite")))) as db:
            phases = [step["phase"] for step in plan(db)["steps"]]
            assert phases == ["cancelled" if cancelled else "failed", "blocked"], phases
            assert db.execute(
                "select json_extract(data,'$.name') from events where kind='tool_start'"
            ).fetchall() == [("run_check",)]
            if fault == "timeout":
                error = db.execute(
                    "select json_extract(data,'$.output.error') from events where kind='tool_end'"
                ).fetchone()
                assert error == ("tool deadline",), error
        print(
            json.dumps(
                {
                    "fault": fault,
                    "phases": phases,
                    "test_starts": len(launched),
                    "git_queries": queries,
                    "mutating_git_calls": 0,
                    "external_connections": 0,
                    "workspace_unchanged": True,
                    "remote_unchanged": True,
                }
            )
        )


def previous_plan(previous, cli):
    with scene(previous, Hold()) as (lab, http, c, db):
        requests = [
            "Repair once if red",
            "git -C . push origin main",
            "Explain the diff",
        ]
        for text in requests:
            c.send("/queue " + text)
            c.receive("pending")
        c.send("/stop")
        c.receive("stopped")
        c.receive("error")
        c.close()
        saved = plan(db)
        assert saved["stopped"]
        with closing(Client(cli, lab, http)) as restarted:
            for step, reason in enumerate(("Conditional follow-ups", "Git actions"), 1):
                restarted.send(f"/live-resume 1 {step}")
                assert reason in restarted.receive("error")["error"]
                assert plan(db) == saved and len(http.seen) == 1
            restarted.send("/live-resume 1 3")
            restarted.receive("result")
            phases = [step["phase"] for step in plan(db)["steps"]]
            assert phases == ["cancelled", "pending", "pending", "completed"]
            assert len(http.seen) == 2 and requests[2] in str(
                http.seen[1]["messages"][-1]
            )
        print(
            json.dumps(
                {"previous_queue": requests, "resume_refused": [1, 2], "phases": phases}
            )
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path)
    parser.add_argument("--previous", type=Path)
    args = parser.parse_args()
    check(args.cli.resolve())
    for fault in ("missing", "timeout", "cancel"):
        interrupted(args.cli.resolve(), fault)
    if args.previous:
        previous_plan(args.previous.resolve(), args.cli.resolve())
