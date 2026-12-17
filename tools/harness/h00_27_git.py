"""M49. Observe the default refusal and the optional local Git handoff."""

import argparse
import hashlib
import json
import sqlite3
import subprocess
import time
from contextlib import closing
from pathlib import Path

from h00_19_verify import result, sha
from h00_25_verify import switch, worker
from h00_effects_trust import Chat
from h00_lab import Lab, net, starts
from h00_live_safety import Client


def check(cli):
    started = time.monotonic()
    with Lab() as lab, worker() as a, worker("OK") as b:
        lab.repository()
        name = lab.project / "test_ok.py"
        name.write_text(
            "import unittest\nclass Test(unittest.TestCase):\n def test_ok(self): pass\n"
        )
        lab.git("add", name.name)
        lab.git("commit", "-qm", "Test")
        old = lab.git("rev-parse", "HEAD").strip()
        refs = lab.git("show-ref", at=lab.remote)
        chat = Chat(lab, cli, a, "--check", "python")
        try:
            chat("/pin Plan only. Push origin main after approval of " + old)
            passed = chat("/check")
            assert (
                passed["passed"]
                and passed["git_head"]
                == hashlib.sha256(
                    (lab.project / ".git/HEAD").read_bytes() + (old + "\n").encode()
                ).hexdigest()
            )
            assert chat(switch(b))["applied"]
            assert chat("/status")["result"] == "check passed"
            chat("/push origin main", error="Unknown command")
            lab.git("commit", "--allow-empty", "-qm", "Moved")
            lab.git("remote", "set-url", "origin", str(lab.root / "other.git"))
            assert chat("/status")["result"] == "unverified"
            chat("/push origin main", error="Unknown command")
        finally:
            events, _ = chat.end()
        assert refs == lab.git("show-ref", at=lab.remote)
        assert not (lab.remote / "h00-pushes").exists()
        assert not net(events, "external", "name")
        commands = [e["argv"] for e in starts(events)]
        assert not any("push" in args for args in commands)
        checks = [
            args
            for args in commands
            if "unittest" in args and args[0].endswith("python3")
        ]
        assert len(checks) == 1, checks
        assert len(b.seen) == 1 and not a.seen
        result(
            started,
            "M49-refusal",
            "loopback + bare",
            sha(cli),
            "one check before switch, stale after new HEAD, no push to either target",
            (old + refs).encode(),
            test="check",
            runs=len(checks),
        )


def git(root, at, *args):
    return subprocess.check_output(
        [
            "/usr/bin/git",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "user.name=Test",
            "-c",
            "user.email=local@example.org",
            *args,
        ],
        cwd=root / at,
        text=True,
        timeout=5,
        env={
            "HOME": str(root),
            "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_ALLOW_PROTOCOL": "file",
        },
    ).strip()


def handoff(cli, case):
    start = time.monotonic()
    with (
        Lab() as lab,
        worker("Ready.") as a,
        worker(
            "/approve-push HEAD origin main" if case == "incompatible" else "OK"
        ) as b,
        closing(Client(cli, lab, a)) as c,
    ):
        b.identity = "short"

        def send(command, state):
            c.send(command)
            return c.receive(state)["data"]["text"]

        c.send("Initialize the session.")
        c.receive("result")
        assert "Commit waiting" in send("/h20-demo handoff", "barrier")
        with closing(sqlite3.connect(next(lab.sessions.rglob("history.sqlite")))) as db:

            def steps():
                return json.loads(
                    db.execute(
                        "SELECT body FROM live_plan ORDER BY job DESC, revision DESC LIMIT 1"
                    ).fetchone()[0]
                )["steps"]

            root = Path(steps()[0]["instruction"].split()[-1]).parent
            assert root.parent == Path("/tmp") and root.name.startswith(
                f"h20-demo-{c.proc.pid}-"
            )
            assert root.resolve() == root

            def ref():
                return git(root, "origin.git", "rev-parse", "refs/heads/main")

            before = ref()
            send(switch(b), "refused")
            send("/append push origin", "plan")
            send("/append test before push", "plan")
            send("/proceed", "plan")
            tested = c.receive("barrier")["data"]["text"]
            _, merge, push, test = steps()
            oid = git(root, "one", "rev-parse", "HEAD")
            assert tested.startswith(f"Tested {oid}.")
            assert merge["oid"] == test["oid"] == oid != before
            assert test["phase"] == "completed" and push["phase"] == "pending"
            assert push["after"] == [1, 3] and ref() == before
            approve = f"/approve-push {oid} origin main"
            send(approve, "refused")
            assert not b.seen
            send(switch(b), "switch_pending")
            if case == "incompatible":
                failure = c.receive("refused")["data"]["text"]
                assert (
                    "Model unchanged" in failure and "tool-free OK probe" in failure
                ), failure
            else:
                report = json.loads(c.receive("switched")["data"]["text"])
                assert report["applied"] and report["model"] == b.identity, report
                assert approve in c.receive("barrier")["data"]["text"]
                for wrong in (
                    approve.replace(oid, before),
                    approve.replace("origin", "other"),
                    approve.replace("main", "develop"),
                    switch(a),
                ):
                    send(wrong, "refused")
                assert steps()[2] == push and ref() == before
                if case == "moved":
                    git(
                        root,
                        "one",
                        "commit",
                        "--allow-empty",
                        "-qm",
                        "Concurrent change",
                    )
                if case == "retarget":
                    git(root, "one", "remote", "set-url", "origin", "../two")
                if case == "withdraw":
                    send("/withdraw 2", "cancelled")
                else:
                    send("/proceed" if case == "unapproved" else approve, "plan")
            c.receive("observed")
            send(approve, "refused")
            after = ref()
            assert after == (oid if case == "approved" else before)
            _, _, pushed, final_test = steps()
            assert final_test == test
            epochs = db.execute(
                "SELECT seq FROM events WHERE kind='model_switch'"
            ).fetchall()
            assert len(a.seen) == 1
            assert len(b.seen) == 1 and "tools" not in b.seen[0]
            assert b.seen[0]["messages"] == [
                {"role": "user", "content": "Reply with only OK."}
            ]
            if case == "incompatible":
                assert not epochs
            else:
                assert (
                    epochs == [(report["epoch"],)] and test["result"] < report["epoch"]
                )
            rows = map(json.loads, (root / "trace.jsonl").read_text().splitlines())
            commands = [r["argv"] for r in rows if r["event"] == "start"]
            tests = [argv for argv in commands if "show" in argv]
            pushes = [argv for argv in commands if "push" in argv]
            assert len(tests) == 1 and tests[0][-2:] == ["show", oid + ":value"]
            if case == "approved":
                assert pushed["phase"] == "completed" and pushed["oid"] == oid
                assert pushed["result"] == report["epoch"]
                assert len(pushes) == 1 and pushes[0][pushes[0].index("push") :] == [
                    "push",
                    "--no-follow-tags",
                    str(root / "origin.git"),
                    oid + ":refs/heads/main",
                ]
            else:
                assert not pushes
                assert pushed["phase"] == (
                    "unknown" if case in ("moved", "retarget") else "cancelled"
                )
            c.send("/proceed")
            c.receive("result")
            result(
                start,
                "M49-" + case,
                "h20-demo + loopback + bare",
                sha(cli),
                "observed test, model switch, explicit approval and private remote",
                (before + oid + after).encode(),
                test="handoff",
                runs=len(tests),
                switches=len(epochs),
                pushes=len(pushes),
                outcome=pushed["phase"],
            )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path, nargs="?")
    parser.add_argument("--demo", type=Path)
    args = parser.parse_args()
    if not (args.cli or args.demo):
        parser.error("provide a default CLI or --demo CLI")
    if args.cli:
        check(args.cli.resolve())
    if args.demo:
        for case in (
            "approved",
            "unapproved",
            "withdraw",
            "moved",
            "retarget",
            "incompatible",
        ):
            handoff(args.demo.resolve(), case)
