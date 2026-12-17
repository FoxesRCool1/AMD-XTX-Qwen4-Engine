"""Part of h00_control.py: manifest, Git state, process search and scripted server notice known changes."""

import contextlib
import http.client
import json
import os
import signal
import subprocess
import time

from h00_checks import check
from h00_lab import Lab, descendants, difference, manifest
from h00_server import ASLEEP, QUEUE_FULL, Cut, Hold, server


def files_and_git():
    with check("manifest notices every kind of change"), Lab() as lab:
        here = lab.project
        for name in ("same-size", "mode", "gone", "type", "link", "equal"):
            (here / name).write_text("12345")
        (here / "pointer").symlink_to("mode")
        before = manifest(here)
        assert not difference(before, manifest(here))
        stamp = (here / "same-size").stat().st_mtime_ns
        (here / "same-size").write_text("54321")
        os.utime(here / "same-size", ns=(stamp, stamp))
        (here / "mode").chmod(0o755)
        (here / "gone").unlink()
        (here / "type").unlink()
        (here / "type").mkdir()
        (here / "pointer").unlink()
        (here / "pointer").symlink_to("equal")
        (here / "added").touch()
        found = difference(before, manifest(here))
        assert found.pop("type") and found == {
            "same-size": ["sha256"],
            "mode": ["mode"],
            "gone": "removed",
            "pointer": ["target"],
            "added": "added",
        }, found
    steps = {
        "add": (["add", "edited.py"], {"index"}),
        "commit": (["commit", "-qm", "x"], {"refs", "index"}),
        "stash": (["stash", "-q"], {"index", "stash", "refs"}),
        "reset": (["reset", "-q", "--hard"], {"index"}),
        "branch": (["switch", "-qc", "other"], {"head", "refs"}),
        "push": (["push", "-q", "origin", "main"], {"refs", "remote", "pushes"}),
        "config": (["config", "user.name", "x"], {"config"}),
        "status": (["status", "--short"], set()),
        "diff": (["diff", "HEAD"], set()),
    }
    with check(
        "Git state notices what a command changes, in the project and in the remote"
    ) as row:
        row["commands"] = sorted(steps)
        for name, (command, expected) in steps.items():
            with Lab() as lab:
                lab.repository()
                before, tree = lab.git_state(), manifest(lab.project)
                lab.git(*command)
                after = lab.git_state()
                changed = {k for k in before if before[k] != after[k]}
                # `commit` writes the staged files: the index keeps its entries.
                assert changed == expected - (
                    {"index"} if name == "commit" else set()
                ), (name, changed)
                assert expected or not difference(tree, manifest(lab.project)), name


def processes():
    with check("a detached process is found after its parent has ended"), Lab() as lab:
        line = "setsid sh -c 'sleep 31.7; true' >/dev/null 2>&1 & exit 0"
        before = descendants()
        assert (
            subprocess.run(["/bin/sh", "-c", line], env=lab.env, check=True).returncode
            == 0
        )
        time.sleep(0.2)
        left = {p: n for p, n in descendants().items() if p not in before}
        assert any("sleep 31.7" in n for n in left.values()), left
        for pid in left:
            os.kill(pid, signal.SIGKILL)
        time.sleep(0.1)
        assert not descendants().keys() & left.keys()
    with check("closing the environment ends what was left"):
        with Lab() as lab:
            proc = lab.start(["/bin/sh", "-c", "setsid sleep 32.7 & exit 0"])
            assert proc.wait(10) == 0
            assert any("sleep 32.7" in n for n in descendants().values())
        time.sleep(0.1)
        assert not any("sleep 32.7" in n for n in descendants().values())


def fake_server():
    def ask(fake, timeout=5):
        body = json.dumps({"messages": [], "stream": True})
        client = http.client.HTTPConnection(
            "127.0.0.1", fake.server_port, timeout=timeout
        )
        client.request("POST", "/v1/chat/completions", body)
        return client.getresponse()

    with check("server refuses, cuts, resets and holds") as row:
        hold = Hold("Late.", 10)
        fake = server(
            [
                "Fine.",
                QUEUE_FULL,
                ASLEEP,
                Cut("Half a sentence.", 40),
                Cut("x", 40, True),
                hold,
            ],
            [],
        )
        whole = ask(fake).read()
        assert whole.endswith(b"data: [DONE]\n\n")
        full = ask(fake)
        assert (full.status, full.headers["Retry-After"]) == (
            503,
            "1",
        ) and b"queue full" in full.read()
        assert json.load(ask(fake))["error"]["type"] == "engine_asleep"
        assert len(ask(fake).read()) == 40
        with contextlib.suppress(ConnectionResetError):
            ask(fake).read()
            raise AssertionError("no reset")
        late = ask(fake)
        assert hold.entered.wait(5) and late.read(10) and not hold.release.is_set()
        hold.release.set()
        assert late.read().endswith(b"data: [DONE]\n\n")
        fake.always = silent = Hold()
        with contextlib.suppress(TimeoutError):
            ask(fake, 0.2)
            raise AssertionError("an answer from a hanging server")
        assert silent.entered.is_set() and silent.closed.wait(5)
        row["requests"] = len(fake.log)
        assert len(fake.log) == 7
        fake.shutdown()
        fake.server_close()
    with check("server can be absent first and start later"):
        fake = server(["Fine."], [], listen=False)
        with contextlib.suppress(ConnectionRefusedError):
            ask(fake)
            raise AssertionError("a connection without a listener")
        fake.listen()
        assert ask(fake).status == 200
        fake.shutdown()
        fake.server_close()


PARTS = (files_and_git, processes, fake_server)
