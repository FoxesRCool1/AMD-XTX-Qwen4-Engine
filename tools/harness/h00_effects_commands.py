"""T03 and the offline part of T04 in todo/2026-12-16-h00.md: every command keeps to its contract, see
h00_contract.py."""

import json
import pathlib
import signal

from h00_checks import check
from h00_contract import (
    AGENT,
    CHAT,
    CHAT_ALLOWED,
    CLI,
    GIT,
    READ,
    SERVER,
    used,
    violations,
)
from h00_effects_model import TURN, left, link
from h00_lab import Lab, descendants, difference, net, read
from h00_server import Hold, server


def contract(cli, srv, model):
    """T03. The contract is in h00_contract.py."""
    request = json.dumps({"messages": [{"role": "user", "content": "Hi"}]})
    http = server(["Hello.", "Hello."], [])
    port = ["--port", str(http.server_port)]
    for program, table in ((cli, CLI), (srv, SERVER)):
        for words, allowed in table.items():
            name = f"T03 {pathlib.Path(program).name} {words}"
            with check(name) as row, Lab() as lab:
                if allowed.weights:
                    link(model, lab.home / "Downloads")
                before, asked = left(lab), len(http.log)
                command = [str(program), *words.split()]
                command += port if words == "agent doctor" else []
                done, events = lab.run(command, request if words == "render" else "")
                assert done.returncode == 0, done.stderr[-600:]
                judge(row, lab, events, allowed, http, asked)
                kept = {k for k in difference(before, left(lab)) if ".cache" not in k}
                assert not kept, kept
    for git in (False, True):
        for words, allowed in AGENT.items():
            where = "Git project" if git else "plain project"
            with check(f"T03 agent {words}, {where}") as row, Lab() as lab:
                if git:
                    lab.repository()
                else:
                    (lab.project / "app.py").write_text("answer = 42\n")
                http.replies.append("Hello.")
                base = [str(cli), "agent"]
                where = ["--workspace", str(lab.project), "--session", "lab"]
                done, _ = lab.run([*base, "run", *where, *port, *TURN])
                assert done.returncode == 0, done.stderr
                before, asked = left(lab), len(http.log)
                state = lab.git_state() if git else None
                command, _, task = words.partition(" ")
                extra = task.split() if command in ("status", "catalog") else [task]
                # A port nobody listens on: a command that needs no server must not notice.
                done, events = lab.run(
                    [*base, command, *where, "--port", "9", *filter(None, extra)]
                )
                refused = git and "--offline" in words
                assert (done.returncode != 0) == refused, (done.returncode, done.stderr)
                programs = allowed.programs | (GIT if git and not refused else set())
                grown = type(allowed)(**{**vars(allowed), "programs": programs})
                judge(row, lab, events, grown, http, asked)
                kept = difference(before, left(lab))
                marks = {p for p in kept if p.endswith("/cancel")}
                assert set(kept) == (
                    marks if "cancel mark" in allowed.writes else set()
                )
                assert not git or lab.git_state() == state
    missing_session(cli)
    chat_metadata(cli, model)
    http.shutdown()


def judge(row, lab, events, allowed, http, asked):
    found = used(lab, events)
    row |= {k: found[k] for k in ("writes", "programs", "weights", "gpu") if found[k]}
    row["asks"] = sorted({path for _, _, path in http.log[asked:]})
    bad = violations(allowed, found, row["asks"])
    assert not bad, bad


def missing_session(cli):
    for name, prepare in (
        ("no session", lambda path: None),
        ("a session directory without a database", lambda p: p.mkdir(parents=True)),
    ):
        with check(f"T03 reading {name} writes nothing") as row, Lab() as lab:
            (lab.project / "app.py").write_text("answer = 42\n")
            http = server(["Hello."], [])
            base = [str(cli), "agent"]
            where = ["--workspace", str(lab.project), "--session"]
            done, _ = lab.run(
                [*base, "run", *where, "lab", "--port", str(http.server_port), *TURN]
            )
            assert done.returncode == 0, done.stderr
            http.shutdown()
            (known,) = lab.sessions.glob("*/lab")
            prepare(known.parent / "other" / "objects")
            before = left(lab)
            for command in ("status", "diff", "tree", "recall", "context", "gc"):
                done, _ = lab.run([*base, command, *where, "other"])
                assert done.returncode != 0, (command, done.stdout)
                row[command] = done.stderr.strip()[-160:]
                assert not (kept := difference(before, left(lab))), (command, kept)


def chat_metadata(cli, model):
    for end in ("/quit", "end of input"):
        with check(f"T03 metadata in a chat, ended by {end}") as row, Lab() as lab:
            link(model, lab.home / "Downloads")
            (lab.project / "app.py").write_text("answer = 42\n")
            http = server([], [])
            lines = [*CHAT, *["/quit"] * (end == "/quit")]
            command = [cli, "agent", "chat", "--workspace", lab.project, "--json"]
            command += ["--port", http.server_port]
            done, events = lab.run([str(c) for c in command], "\n".join(lines) + "\n")
            http.shutdown()
            assert done.returncode == 0, done.stderr
            told = [json.loads(x) for x in done.stdout.splitlines()]
            failed = {
                a: t["error"] for a, t in zip(CHAT, told, strict=True) if "error" in t
            }
            row["errors"] = failed
            found = used(lab, events)
            row["asks"] = sorted({path for _, _, path in http.log})
            assert not http.seen, "a metadata command started an inference"
            assert not (bad := violations(CHAT_ALLOWED, found, row["asks"])), bad


def leftovers(cli):
    """The end of a client, also by a signal in the middle of an answer, leaves no process."""
    for number in (signal.SIGTERM, signal.SIGINT, signal.SIGKILL):
        with check(f"T03 end by {number.name} during an answer") as row, Lab() as lab:
            wait = Hold("Late.")
            http = server([wait], [])
            command = [cli, "agent", "run", "--workspace", lab.project, "--port"]
            proc = lab.start([str(c) for c in [*command, http.server_port, "Hello"]])
            assert wait.entered.wait(10)
            proc.send_signal(number)
            row["exit"] = proc.wait(10)
            assert wait.closed.wait(5), "the connection stayed open"
            events = read(lab.log(proc))
            assert not used(lab, events)["left"] and not descendants()
            assert len(http.seen) == 1
            http.shutdown()


# T04. Why `agent --offline` refuses, and the words that have to say so.
REFUSED = {
    "run Fix it": "not a status question",
    "chat": "not a status question",
    "btw --reference Did you test it?": "not a status question",
    "run --task-pipe": "not a status question",
    "correct 1 text": "not a status question",
    "status --check python": "start other programs",
}


def offline(cli, srv, model):
    """Two options share a name: the agent's answers status only, the server's keeps the listener local."""
    with (
        check("T04 agent --offline names its reason and does nothing") as row,
        Lab() as lab,
    ):
        (lab.project / "app.py").write_text("answer = 42\n")
        http = server(["Hello."], [])
        where = ["--workspace", str(lab.project), "--port", str(http.server_port)]
        done, _ = lab.run([str(cli), "agent", "run", *where, *TURN])
        assert done.returncode == 0, done.stderr
        asked, before = len(http.log), left(lab)
        for words, reason in (*REFUSED.items(), ("status", "needs Git")):
            if reason == "needs Git":
                (lab.project / ".git").mkdir()
                before = left(lab)
            done, events = lab.run(
                [str(cli), "agent", *words.split(), "--offline", *where]
            )
            row[words] = done.stderr.strip()
            assert done.returncode, (words, done.stdout)
            assert reason in done.stderr and "127.0.0.1" in done.stderr, (
                words,
                done.stderr,
            )
            assert not violations(READ, used(lab, events)), (words, used(lab, events))
            assert len(http.log) == asked and left(lab) == before, words
        http.shutdown()
    with (
        check(
            "T04 server --offline accepts loopback numbers only, without a lookup"
        ) as row,
        Lab() as lab,
    ):
        link(model, lab.home / "Downloads")
        for host, accepted in (
            ("127.0.0.1", True),
            ("127.0.0.2", True),
            ("::1", True),
            ("localhost", False),
            ("0.0.0.0", False),
            ("::", False),
            ("192.0.2.1", False),
            ("h00-lab.invalid", False),
        ):
            command = [srv, "--offline", "--host", host, "--print-config"]
            done, events = lab.run([str(c) for c in command])
            row[host] = done.returncode
            assert (done.returncode == 0) == accepted, (host, done.stderr)
            assert accepted or "loopback" in done.stderr
            assert not net(events, "external", "name", "loopback"), host
    with (
        check(
            "T04 both helps say what the option means and that nothing else connects"
        ) as row,
        Lab() as lab,
    ):
        agent = lab.run([str(cli), "agent", "--help"])[0].stdout
        own = lab.run([str(srv), "--help"])[0].stdout
        row["agent"] = agent[agent.index("--offline") :][:220]
        row["server"] = own[own.index("--offline") :][:220]
        assert "127.0.0.1" in row["agent"] and "never connects" in row["server"]
