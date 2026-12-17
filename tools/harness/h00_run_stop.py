"""T14 and T15 of todo/2026-12-16-h00.md: every way to stop the client, during a test, an answer and a queue."""

import contextlib
import json
import os
import pathlib
import signal
import subprocess
import termios
import time

from h00_checks import check
from h00_lab import Lab, descendants
from h00_run_idle import drain, opened, plain, usage
from h00_server import Hold, server
from h00_sessions import call

# Ignores every polite signal and leaves a child in a session of its own.
STUBBORN = """import signal, subprocess, time, unittest
class T(unittest.TestCase):
    def test(self):
        for s in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP): signal.signal(s, signal.SIG_IGN)
        subprocess.Popen(["/usr/bin/sleep", "301"], start_new_session=True)
        time.sleep(300)
"""
ESC, CTRL_C, LEAVE = b"\x1b", b"\x03", b"\x1b[?1049l"


def until(condition, seconds=5):
    end = time.monotonic() + seconds
    while not condition():
        if time.monotonic() > end:
            return False
        time.sleep(0.01)
    return True


def stubborn():
    return [c for c in descendants().values() if "sleep 301" in c or "unittest" in c]


class Scene:
    """A project, a server and a client that is busy with `phase`."""

    def __init__(self, lab, cli, phase):
        self.lab, self.cli, self.phase = lab, cli, phase
        (lab.project / "test_app.py").write_text(STUBBORN)
        self.hold = Hold("word " * 200, 400)
        first = [call("run_check")] if phase == "test" else self.hold
        replies = [first, "Second.", "Third.", "Fourth.", "Fifth."]
        self.http = server(replies, [])
        self.options = ["--port", str(self.http.server_port), "--check", "python"]

    def command(self, *words):
        line = [self.cli, "agent", *words, "--workspace", self.lab.project]
        return [str(c) for c in line]

    def call(self, *words):
        return subprocess.run(
            self.command(*words),
            env=self.lab.env,
            cwd=self.lab.project,
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )

    def busy(self):
        if self.phase == "test":
            assert until(lambda: any("sleep 301" in c for c in stubborn()), 10)
        else:
            assert self.hold.entered.wait(10), "the answer never began"

    def stop(self, proc, how):
        if how == "cancel":
            assert self.call("cancel").returncode == 0
        else:
            proc.send_signal(getattr(signal, how))

    def after(self, row, killed=False):
        """Nothing is left over, and the session goes on without repair unless the client was killed."""
        assert until(lambda: not stubborn(), 3), stubborn()
        if self.phase != "test":
            assert self.hold.closed.wait(3), "the server still writes to the client"
        seen = len(self.http.seen)
        told = json.loads(self.call("status", "--json").stdout)["data"]
        row["pending"] = told["pending"]
        done = self.call("run", "--json", "--non-stream", *self.options, "Next")
        if killed and self.phase == "test":
            assert done.returncode == 2 and "/restore last" in done.stderr, done.stderr
            assert len(self.http.seen) == seen, "a killed run was repeated"
            assert self.call("restore", "last").returncode == 0
            done = self.call("run", "--json", "--non-stream", *self.options, "Next")
        assert done.returncode == 0, done.stderr[-300:]
        assert len(self.http.seen) == seen + 1
        assert told["pending"] is None or killed, told

    def close(self):
        self.hold.release.set()
        self.http.shutdown()
        for pid in descendants():
            with contextlib.suppress(OSError):
                os.kill(pid, signal.SIGKILL)


@contextlib.contextmanager
def scene(cli, phase):
    with Lab() as lab:
        found = Scene(lab, cli, phase)
        try:
            yield found
        finally:
            found.close()


def command_line(cli):
    for phase in ("test", "answer"):
        for how in ("SIGINT", "cancel", "SIGTERM", "SIGHUP", "SIGKILL"):
            with (
                check(f"T14 run, {how} during a running {phase}") as row,
                scene(cli, phase) as s,
            ):
                pipes = {"stdout": subprocess.PIPE, "stderr": subprocess.PIPE}
                proc = subprocess.Popen(
                    s.command("run", "--json", *s.options, "Go"),
                    env=s.lab.env,
                    cwd=s.lab.project,
                    text=True,
                    **pipes,
                )
                s.busy()
                asked = time.monotonic()
                s.stop(proc, how)
                _, err = proc.communicate(timeout=5)
                row["ended after ms"] = round((time.monotonic() - asked) * 1000)
                row["exit"] = proc.returncode
                # A shell or service manager has to see that its own signal ended the program.
                expected = 2 if how in ("SIGINT", "cancel") else -getattr(signal, how)
                assert proc.returncode == expected, (proc.returncode, err[-300:])
                if expected == 2:
                    assert "cancelled" in err, err
                s.after(row, how == "SIGKILL")


def terminal(cli):
    stays = (("Esc", ESC), ("Ctrl+C", CTRL_C), ("SIGINT", None), ("cancel", None))
    for phase in ("test", "answer"):
        for how, key in stays:
            with (
                check(
                    f"T14 terminal, {how} during a running {phase} with two entries waiting"
                ) as row,
                scene(cli, phase) as s,
                plain(s.lab, cli, *s.options, w=120, session="default") as term,
            ):
                term.until("fixture")
                term.send("Go\r")
                s.busy()
                for text in ("one\r", "two\r", "draft"):
                    term.send(text)
                    drain(term, 0.05)
                term.send(key) if key else s.stop(term.proc, how)
                term.until("cancelled")
                term.until("Second.")
                term.until("Third.")
                drain(term, 0.3)
                # The draft is still in the input line.
                term.resize(119, 24)
                term.until("draft")
                asked = [r["messages"][-1]["content"] for r in s.http.seen]
                assert asked == ["Go", "one", "two"], asked
                term.send(b"\x15\x04")
                assert until(lambda: term.proc.poll() is not None)
                s.after(row)
        for how in ("SIGTERM", "SIGHUP", "lost", "SIGKILL"):
            name = "the terminal disappears" if how == "lost" else how
            with (
                check(
                    f"T14 terminal, {name} during a running {phase} with two entries waiting"
                ) as row,
                scene(cli, phase) as s,
            ):
                ending(row, s, how)


def ending(row, s, how):
    term = opened(s.lab, s.cli, *s.options, w=120, session="default")
    ends = [term.master, term.slave]
    try:
        term.until("fixture")
        term.send("Go\r")
        s.busy()
        for text in ("one\r", "/mcp call big much {}\r", "draft"):
            term.send(text)
            drain(term, 0.05)
        cpu = usage(term.proc.pid)["own cpu s"]
        asked = time.monotonic()
        if how == "lost":
            # Nobody reads or writes any more, as after closing the window.
            while ends:
                os.close(ends.pop())
        else:
            s.stop(term.proc, how)
        if not until(lambda: term.proc.poll() is not None, 6):
            spent = usage(term.proc.pid)["own cpu s"] - cpu
            raise AssertionError(f"still running after 6 s, {spent:.1f} s of CPU")
        row["ended after ms"] = round((time.monotonic() - asked) * 1000)
        row["exit"] = term.proc.returncode
        if how == "SIGTERM":
            drain(term, 0.1)
            assert LEAVE in term.data and term.proc.returncode == 0
            assert termios.tcgetattr(term.slave) == term.original
            text = term.data.split(LEAVE)[-1].decode()
            row["told"] = text.strip()
    finally:
        term.proc.kill()
        term.proc.wait()
        while ends:
            os.close(ends.pop())
    assert len(s.http.seen) == 1
    s.after(row, how == "SIGKILL")
    if how == "SIGTERM":
        assert "one" in text and "draft" in text, "the waiting entries are gone"
        assert "much" not in text, "shows the arguments of a private command"


def prompt(cli):
    """The line client between two turns, when nothing runs."""
    for how in ("SIGINT", "SIGTERM", "SIGHUP", "end of input"):
        with check(f"T14 chat, {how} at the prompt after a turn") as row, Lab() as lab:
            http = server(["Hello."], [])
            command = [cli, "agent", "chat", "--json", "--workspace", lab.project]
            command += ["--port", http.server_port]
            pipes = dict.fromkeys(("stdin", "stdout", "stderr"), subprocess.PIPE)
            proc = subprocess.Popen(
                [str(c) for c in command],
                env=lab.env,
                cwd=lab.project,
                text=True,
                **pipes,
            )
            try:
                proc.stdin.write("Hi\n")
                proc.stdin.flush()
                assert "Hello." in proc.stdout.readline()
                time.sleep(0.2)
                if how == "end of input":
                    proc.stdin.close()
                else:
                    proc.send_signal(getattr(signal, how))
                assert until(lambda proc=proc: proc.poll() is not None, 3), (
                    "does not react"
                )
                row["exit"] = proc.returncode
            finally:
                proc.kill()
                proc.wait()
                http.shutdown()


def global_stop(cli):
    """T15. Esc ends one turn. /stop closes the whole plan until someone picks a step, also after a crash."""
    for how in ("stop", "crash"):
        with (
            check(f"T15 two waiting changes, then {how}: nothing restarts") as row,
            scene(cli, "answer") as s,
        ):
            s.lab.env["AMD_H20_LIVE"] = "explicit"
            term = opened(s.lab, cli, *s.options, w=140)
            try:
                term.until("fixture")
                term.send("Go\r")
                s.busy()
                for text in ("/append Also one", "/queue Then two"):
                    term.send(text + "\r")
                    term.until("saved")
                if how == "stop":
                    term.send("/stop\r")
                    term.until("Dispatch locked")
                    term.until("Cancelled")
            finally:
                term.proc.kill()
                term.proc.wait()
                os.close(term.master)
                os.close(term.slave)
            s.hold.release.set()
            assert len(s.http.seen) == 1
            with plain(s.lab, cli, *s.options, w=140) as term:
                term.until("fixture")
                drain(term, 3)
                assert len(s.http.seen) == 1, "a waiting change started by itself"
                if how == "stop":
                    # Only this one step, not the one that depended on the stopped turn.
                    term.send("/live-resume 1 2\r")
                    term.until("Step 2 Completed")
                    drain(term, 1)
                else:
                    # How the first turn ended is unknown. The plan can be read, but not continued.
                    term.send("/live-resume 1 2\r")
                    term.until("expected a stopped job")
                    term.send("/live-plan 1\r")
                    term.until("Then two")
            asked = [r["messages"][-1]["content"] for r in s.http.seen[1:]]
            row["sent after the restart"] = asked
            assert asked == (["Then two"] if how == "stop" else []), asked


def ignored(cli):
    with (
        check("T14 run under nohup goes on after SIGHUP") as row,
        scene(cli, "answer") as s,
    ):
        proc = subprocess.Popen(
            ["/usr/bin/nohup", *s.command("run", "--json", *s.options, "Go")],
            env=s.lab.env,
            cwd=s.lab.project,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            stdin=subprocess.DEVNULL,
            text=True,
        )
        s.busy()
        proc.send_signal(signal.SIGHUP)
        time.sleep(0.5)
        assert proc.poll() is None, proc.returncode
        s.hold.release.set()
        out, _ = proc.communicate(timeout=10)
        row["exit"] = proc.returncode
        assert proc.returncode == 0 and "word word" in out


def run(cli):
    command_line(cli)
    terminal(cli)
    prompt(cli)
    ignored(cli)
    global_stop(cli)


if __name__ == "__main__":
    import sys

    from h00_checks import finish, rows

    run(pathlib.Path(sys.argv[1]).resolve())
    code = finish()
    print(*map(json.dumps, rows), sep="\n")
    sys.exit(code)
