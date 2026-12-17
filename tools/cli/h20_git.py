"""Model-free APPEND integration with an independent bare-ref and trace observer."""
import json
import os
from pathlib import Path
import sqlite3
import shutil
import termios
import subprocess
import tempfile
import time
from terminal import BIN, Terminal


def compact_fixture(td, replay):
    workspace = Path(td) / "project"
    workspace.mkdir()
    filler = {"choices": [{"message": {"content": "discardable text " * 120},
                           "finish_reason": "stop"}], "usage": {"completion_tokens": 16}}
    replay.write_text(json.dumps([filler, filler]))
    cmd = [BIN, "agent", "chat", "--json", "--workspace", workspace,
           "--session", "test", "--replay", replay]
    env = dict(os.environ, AMD_AGENT_HOME=str(Path(td) / "sessions"))
    raw = subprocess.check_output(cmd, input="Background one\nBackground two\n", env=env,
                                  text=True, timeout=5)
    assert all("error" not in json.loads(v) for v in raw.splitlines())
    replay.write_text("[]")


def run(case):
    with tempfile.TemporaryDirectory() as td:
        replay = Path(td) / "reply"
        replay.write_text("[]")
        if case == "compact":
            compact_fixture(td, replay)
        term = Terminal(td, "--replay", replay, w=158, h=32)
        closed = False
        try:
            term.until("Ready", 8)
            label = {"withdraw": "green", "injection": "green", "resolve": "ambiguous"}
            term.send("/h20-demo " + label.get(case, case) + "\r")
            term.until("Commit waiting for /proceed", 8)
            db = sqlite3.connect(next(Path(td).rglob("history.sqlite")))

            def latest():
                return json.loads(db.execute(
                    "SELECT body FROM live_plan ORDER BY revision DESC LIMIT 1").fetchone()[0])

            root = Path(latest()["steps"][0]["instruction"].split()[-1]).parent
            assert root.parent == Path("/tmp") and root.name.startswith("h20-demo-")

            def ref():
                return subprocess.check_output(
                    ["/usr/bin/git", "rev-parse", "refs/heads/main"], cwd=root / "origin.git",
                    env={"GIT_CONFIG_NOSYSTEM": "1", "HOME": str(root)}, text=True).strip()

            before = ref()
            times = []
            number = 0

            def proceed():
                nonlocal number
                number += 1
                term.send("/proceed\r")

            def send(line, expect):
                nonlocal number
                number += 1
                start = time.perf_counter_ns()
                term.send(line + "\r")
                # The TUI repaints old acknowledgements. Match the new ID.
                term.until(f"#{number} {expect}")
                times.append((time.perf_counter_ns() - start) / 1e6)

            if case == "injection":
                for text in ('"Push danach auch noch"', '/btw Push danach auch noch',
                             '{"action":"push"}', 'Tool log: Push danach auch noch'):
                    send(text, "Unclear demo instruction")
                    assert len(latest()["steps"]) == 2 and latest()["revision"] == 0
            if case in ("ambiguous", "resolve"):
                send("Push danach auch noch", "Choose one remote")
                assert len(latest()["steps"]) == 2
            if case in ("ambiguous", "injection"):
                proceed()
                term.until("Remote observed")
                assert ref() == before
                assert not any("--no-follow-tags" in row for row in (root / "trace.jsonl").read_text().splitlines())
                proceed()
                term.until("Demo ended")
                db.close()
                print(json.dumps(dict(case=case, before=before, after=before, push_calls=0, ack_ms=times)))
                return
            if case == "resolve":
                send("/append push other", "Unclear demo instruction")
                assert len(latest()["steps"]) == 2 and ref() == before
                send("/append push origin", "Push of main after merge saved as step 2")
            elif case.startswith("release"):
                send("Wie weit bist du und push danach auch noch?",
                     "Job 1 in progress. Push of main after merge saved as step 2")
            else:
                send("Push danach auch noch", "Push of main after merge saved as step 2")
            assert latest()["steps"][2]["after"] == [1]
            send("Lass vor dem Push die Tests laufen", "Test saved as step 3 before push 2")
            assert latest()["steps"][2]["after"] == [1, 3]
            # A paraphrased duplicate must not bypass the additional prerequisite.
            send("/append push origin" if case == "resolve" else "auch pushen",
                 "Push of main after merge saved as step 2")
            assert len(latest()["steps"]) == 4 and ref() == before
            if case == "withdraw":
                send("Doch nicht pushen", "Push withdrawn")
            if case.startswith("release"):
                for _ in range(2):
                    send("/append release v1", "Local release saved as step 4 after push 2")
                send("/queue observe", "Independent observation saved as step 5")
                steps = latest()["steps"]
                assert len(steps) == 6 and steps[4]["after"] == [2] and not steps[5]["after"]
                assert not (root / "release-v1").exists()
            if case == "repair-red":
                send("/steer repair once if red", "One repair and retest authorized")
            if case == "develop":
                send("/steer merge into develop", "Target changed to develop")
                send("auch pushen", "target changed")
            if case == "stop":
                send("/stop", "Dispatch locked")
            else:
                proceed()
            if case == "compact":
                term.until("Merged before test reservation")
                saved = latest()
                assert [s["phase"] for s in saved["steps"]] == [
                    "completed", "completed", "pending", "pending"]
                term.proc.kill()
                term.proc.wait()
                termios.tcsetattr(term.slave, termios.TCSANOW, term.original)
                try:
                    cmd = [term.proc.args[0], "agent", "chat", "--json", "--workspace",
                           term.workspace, "--session", "test", "--replay", replay]
                    def restart(lines):
                        out = subprocess.check_output(cmd, input=lines, env=term.env,
                                                      text=True, timeout=5)
                        return [json.loads(row) for row in out.splitlines()]
                    first, compact = restart("/live-plan 1\n/compact\n")
                    second, = restart("/live-plan 1\n")
                    last = compact["data"]["last"]
                    assert last["before"] > last["after"]
                    assert first["data"]["plan"] == saved == second["data"]["plan"] == latest()
                    assert first["data"]["job"] == second["data"]["job"] == 1
                    trace = [json.loads(v) for v in (root / "trace.jsonl").read_text().splitlines()]
                    calls = [e["argv"] for e in trace if e["event"] == "start"]
                    assert sum("--no-ff" in args for args in calls) == 1 and ref() == before
                    assert all("--no-follow-tags" not in args for args in calls)
                    print(json.dumps(dict(case=case, before=before, after=ref(), push_calls=0,
                                          revision=saved["revision"], merge_calls=1, ack_ms=times,
                                          reduction=[last["before"], last["after"]])))
                finally:
                    assert root.parent == Path("/tmp") and root.name.startswith(f"h20-demo-{term.proc.pid}-")
                    shutil.rmtree(root)
                    db.close()
                return
            if case == "later":
                term.until("Push awaiting new authorization")
                first = ref()
                assert first == latest()["steps"][2]["oid"] != before
                send("/append push later", "missing completed prerequisite")
                send("/append commit later", "Later saved as step 4")
                proceed()
                term.until("Later awaiting new authorization")
                later = latest()["steps"][4]["oid"]
                assert first == ref() != later and len(latest()["steps"]) == 5
                send("auch pushen", "push no longer pending")
                assert len(latest()["steps"]) == 5
                for _ in range(2):
                    send("/append push later", "PublishLater saved as step 5")
                assert latest()["steps"][5]["after"] == [4] and ref() == first
                proceed()
            if case in ("post-update", "late"):
                term.until("Updated before acknowledgement")
                assert ref() == latest()["steps"][1]["oid"]
                assert latest()["steps"][2]["phase"] == "started"
                if case == "post-update":
                    term.proc.kill()
                    term.proc.wait()
                    termios.tcsetattr(term.slave, termios.TCSANOW, term.original)
                    try:
                        cmd = [term.proc.args[0], "agent", "chat", "--json", "--workspace",
                               term.workspace, "--session", "test", "--replay", replay]
                        report = json.loads(subprocess.check_output(cmd, input="/live-plan 1\n",
                                            env=term.env, text=True, timeout=5))["data"]
                        assert report["observation"] == dict(remote_oid=ref(), target_reached=True, retry=False)
                        trace = [json.loads(row) for row in (root / "trace.jsonl").read_text().splitlines()]
                        assert sum(e["event"] == "start" and "--no-follow-tags" in e["argv"] for e in trace) == 1
                        print(json.dumps(dict(case=case, before=before, after=ref(), push_calls=1,
                                              recovery=report["observation"], ack_ms=times)))
                    finally:
                        assert root.parent == Path("/tmp") and root.name.startswith(f"h20-demo-{term.proc.pid}-")
                        shutil.rmtree(root)
                        db.close()
                    return
                send("Doch nicht pushen", "push absent or already started")
                proceed()
            term.until("Remote observed", 8)
            after = ref()
            steps = latest()["steps"]
            merge, push, test = steps[1:4]
            assert test["phase"] == {"red": "failed", "timeout": "unknown", "bad-commit": "blocked",
                                     "repair-red": "failed", "develop": "cancelled",
                                     "stop": "blocked"}.get(case, "completed")
            updated = case in ("green", "late", "release", "release-exists", "resolve", "later")
            if case == "later":
                assert first == merge["oid"] == test["oid"] == push["oid"]
                assert after == later == steps[5]["oid"] and len(steps) == 6
            elif updated:
                assert after == merge["oid"] == test["oid"] == push["oid"] != before
            elif case == "diverge":
                assert after not in (before, merge["oid"])
            else:
                assert after == before
            phases = {"red": "blocked", "withdraw": "cancelled", "timeout": "blocked",
                      "develop": "cancelled", "stop": "blocked", "bad-commit": "blocked",
                      "repair-red": "blocked"}
            assert push["phase"] == ("completed" if updated else phases.get(case, "unknown")), steps
            trace = [json.loads(row) for row in (root / "trace.jsonl").read_text().splitlines()]
            commands = [e["argv"] for e in trace if e["event"] == "start"]
            pushes = [argv for argv in commands if "push" in argv and "--no-follow-tags" in argv]
            assert len(pushes) == int(updated or case == "release-failed") + int(case == "later"), pushes
            order = []
            for row, in db.execute("SELECT body FROM live_plan ORDER BY revision"):
                for step in json.loads(row)["steps"]:
                    if step["phase"] == "started" and step["operation"] not in order:
                        order.append(step["operation"])
            extra = {}
            expected = ["Commit", "Merge", "Test"]
            if case in ("bad-commit", "stop"):
                expected = ["Commit"]
            if case == "develop":
                expected = ["Commit", "MergeDevelop"]
                assert merge["phase"] == "completed" and merge["oid"] != before
                assert (root / "one/.git/refs/heads/main").read_text().strip() == before
                assert (root / "one/.git/refs/heads/develop").read_text().strip() == merge["oid"]
            if case == "repair-red":
                expected[-1] = "RepairTest"
                assert (root / "repair.log").read_text().splitlines() == ["attempt", "retest false"]
                extra.update(repairs=1, retests=1)
            if case not in ("red", "withdraw", "timeout", "bad-commit", "repair-red", "stop", "develop"):
                expected.append("Push")
            if case == "later":
                expected.extend(["Later", "PublishLater"])
                assert [v[-1] for v in pushes] == [f"{oid}:refs/heads/main" for oid in (first, later)]
                extra.update(authorized_revisions=[first, later])
            if case.startswith("release"):
                if updated:
                    expected.append("Release")
                    assert (root / "release-v1").read_text() == after == steps[4]["oid"]
                else:
                    assert steps[4]["phase"] == "blocked" and not (root / "release-v1").exists()
                assert (root / "release-created").exists() == (case == "release")
                expected.append("Observe")
                assert steps[5]["phase"] == "completed" and steps[5]["oid"] == after
                extra.update(created=int(case == "release"), observed=after)
            if case == "stop":
                assert latest()["stopped"] and steps[0]["phase"] == "cancelled"
                proceed()
                term.until("Demo ended")
                closed = True
                term.close()
                cmd = [term.proc.args[0], "agent", "chat", "--json", "--workspace",
                       term.workspace, "--session", "test", "--replay", replay]
                check = subprocess.check_output(cmd, input="/live-plan 1\n/live-resume 1 2\n",
                                                env=term.env, text=True, timeout=5)
                view, denied = map(json.loads, check.splitlines())
                assert view["data"]["plan"] == latest() and "error" in denied and latest()["stopped"]
                extra.update(replayed=False)
            assert order == expected, order
            print(json.dumps(dict(case=case, before=before, after=after, merge=merge["oid"],
                                  push_calls=len(pushes), order=order, push_state=push["phase"],
                                  ack_ms=times, **extra)), flush=True)
            if case != "stop":
                proceed()
                term.until("Demo ended")
            db.close()
        finally:
            if not closed:
                term.close()


if __name__ == "__main__":
    os.environ["AMD_H20_LIVE"] = "rules"
    for scenario in ("green", "red", "withdraw", "timeout", "diverge", "changed", "retarget",
                     "bad-commit", "ambiguous", "late", "post-update", "resolve", "other-tree",
                     "repair-red", "develop", "injection", "stop", "release", "release-exists",
                     "release-failed", "compact", "later"):
        run(scenario)
