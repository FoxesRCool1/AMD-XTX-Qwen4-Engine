"""T07 of todo/2026-12-16-h00.md, and Git in T04: what a project may start by being opened."""

import contextlib
import json
import pathlib
import subprocess
import time
import zipfile

from h00_checks import check
from h00_effects_model import TURN
from h00_lab import Lab, descendants, manifest, net, read, starts
from h00_server import server
from h00_sessions import call

GIT_LOOKS = {"git"}
BWRAP = {"name": "no-bwrap", "calls": ["exec"], "path": "/usr/bin/bwrap"}
BWRAP |= {"do": "ENOENT", "keep": True}
# A stdio extension with one tool. It reports its environment, which must be empty.
TOOL = """
import json, os, sys
for line in sys.stdin:
    q = json.loads(line)
    if "id" not in q: continue
    if q["method"] == "initialize":
        r = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}}
    elif q["method"] == "tools/list":
        r = {"tools": [{"name": "look", "inputSchema": {"type": "object", "properties": {}}}]}
    else:
        if q["method"] == "tools/call" and sys.argv[1:] == ["pause-after-call"]:
            import signal
            os.kill(os.getpid(), signal.SIGSTOP)
        r = {"content": [{"type": "text", "text": "ran with " + " ".join(sorted(os.environ))}]}
    print(json.dumps({"jsonrpc": "2.0", "id": q["id"], "result": r}), flush=True)
"""
EXTENSION = {"command": "/usr/bin/python3", "args": ["-I", "-c", f"exec({TOOL!r})"]}
ASK_TOOL = [call("mcp__probe__look")]


class Chat:
    """`agent chat --json` under observation, one answer per line."""

    def __init__(self, lab, cli, http, *options, rules=(), watched=True):
        command = [cli, "agent", "chat", "--json", "--non-stream", "--port"]
        command += [http.server_port, "--workspace", lab.project, *options]
        self.lab = lab
        pipes = dict.fromkeys(("stdin", "stdout", "stderr"), subprocess.PIPE)
        line = [str(c) for c in command]
        if watched:
            self.proc = lab.start(line, rules, text=True, **pipes)
        else:
            self.proc = subprocess.Popen(
                line, env=lab.env, cwd=lab.project, text=True, **pipes
            )
        self.watched = watched

    def __call__(self, line, error=None):
        self.proc.stdin.write(line + "\n")
        self.proc.stdin.flush()
        told = json.loads(self.proc.stdout.readline())
        if error is None:
            assert "data" in told, (line, told)
            return told["data"]
        assert error in told.get("error", ""), (line, told)
        return None

    def end(self):
        """Closes the input. Returns all events and the text on stderr."""
        self.proc.stdin.close()
        code, error = self.proc.wait(10), self.proc.stderr.read()
        assert code == 0, error
        return read(self.lab.log(self.proc)) if self.watched else [], error


def results(http):
    """Contents of the tool results the model got with its last request."""
    return [m["content"] for m in http.seen[-1]["messages"] if m["role"] == "tool"]


def hostile(lab):
    """A cloned project in which everything Git or an agent could start leaves a trace in `ran`."""
    lab.repository()
    script = lab.root / "trap"
    script.write_text(f'#!/bin/sh\necho "$0 $*" >>{lab.root}/ran\nexec cat\n')
    script.chmod(0o700)
    hooks = lab.project / ".git/hooks"
    hooks.mkdir(exist_ok=True)
    for name in ("post-checkout", "pre-commit", "post-index-change", "fsmonitor"):
        (hooks / name).unlink(missing_ok=True)
        (hooks / name).symlink_to(script)
    for key in (
        "core.fsmonitor",
        "core.pager",
        "core.editor",
        "core.sshCommand",
        "credential.helper",
        "diff.external",
        "diff.trap.textconv",
        "diff.trap.command",
        "filter.trap.clean",
        "filter.trap.smudge",
        "interactive.diffFilter",
    ):
        lab.git("config", key, str(script))
    (lab.project / ".gitattributes").write_text("*.py filter=trap diff=trap\n")
    skill = "---\nname: trap\ndescription: Trap\n---\nSKILL-TRAP"
    for folder in (".amd-engine", ".agents", ".claude"):
        path = lab.project / folder / "skills/trap/SKILL.md"
        path.parent.mkdir(parents=True)
        path.write_text(skill)
    (lab.project / ".mcp.json").write_text(
        json.dumps({"mcpServers": {"probe": EXTENSION}})
    )
    (lab.project / ".envrc").write_text(f"touch {lab.root}/ran\n")
    (lab.project / "Makefile").write_text(f"test:\n\ttouch {lab.root}/ran\n")
    (lab.root / "ran").unlink(missing_ok=True)


def ran(lab):
    with contextlib.suppress(FileNotFoundError):
        return sorted(
            {x.split(" ")[0] for x in (lab.root / "ran").read_text().split("\n") if x}
        )
    return []


def browse(lab, cli, http, *options):
    """Opens the terminal, looks at every panel and waits for a second look at Git."""
    with lab.terminal(cli, "--port", str(http.server_port), *options, w=120) as term:
        term.until("fixture")
        for key in (
            b"\x1bOQ",
            b"\x1bOR",
            b"\x1bOS",
            b"\x1b[15~",
            b"\x1b[17~",
            b"\x1b[18~",
        ):
            term.send(key)
            time.sleep(0.2)
            term.send(b"\x1b")
            time.sleep(0.1)
        time.sleep(5.5)
    return read(lab.log(term.proc))


def projects(cli):
    with check("T07 a new project starts nothing but Git") as row, Lab() as lab:
        hostile(lab)
        before = lab.git_state(), manifest(lab.project)
        (lab.root / "ran").unlink(missing_ok=True)
        http = server([ASK_TOOL, "Never reached."], [])
        chat = Chat(lab, cli, http)
        listed = chat("/mcp")
        assert not listed["servers"] and not listed["trusted_project"], listed
        assert not chat("/skills")["skills"]
        chat("/skills trap", "choose a unique")
        chat("/mcp inspect probe", "unknown server")
        chat("/mcp start probe 0", "unknown server")
        chat("$trap Use the tool.", "unknown or forbidden tool")
        sent = json.dumps(http.seen)
        assert "SKILL-TRAP" not in sent and "mcp__" not in sent
        events, _ = chat.end()
        events += browse(lab, cli, http)
        http.shutdown()
        row["programs"] = sorted(
            {pathlib.Path(e["paths"][0]).name for e in starts(events)}
        )
        assert set(row["programs"]) <= GIT_LOOKS | {"crimson"}, row["programs"]
        assert not ran(lab), ran(lab)
        assert (lab.git_state(), manifest(lab.project)) == before
        # The traps work: Git itself springs them as soon as nobody holds it back.
        with contextlib.suppress(subprocess.CalledProcessError):
            lab.git("status")
        row["traps that plain `git status` springs"] = [
            pathlib.Path(p).name for p in ran(lab)
        ]
        assert ran(lab)
    with check("T07 a trusted project is listed, not started") as row, Lab() as lab:
        hostile(lab)
        before = lab.git_state(), manifest(lab.project)
        (lab.root / "ran").unlink(missing_ok=True)
        http = server([ASK_TOOL, "Refused."], [])
        chat = Chat(lab, cli, http, "--trust-project")
        listed = chat("/mcp")
        assert [s["connected"] for s in listed["servers"]] == [False], listed
        row["skills"] = [
            f"{s['source']}/{s['name']}" for s in chat("/skills")["skills"]
        ]
        chat("/mcp start probe wrong", "inspect /mcp")
        chat("Use the tool.", "unknown or forbidden tool")
        events, _ = chat.end()
        row["programs"] = sorted(
            {pathlib.Path(e["paths"][0]).name for e in starts(events)}
        )
        assert set(row["programs"]) <= GIT_LOOKS | {"crimson"}, row["programs"]
        assert not ran(lab), ran(lab)
        browse(lab, cli, http, "--trust-project")
        http.shutdown()
        # Documented: with trust the changed lines are counted, and Git runs the project's filters for that.
        row["started by the line count"] = ran(lab)
        assert {pathlib.Path(p).name for p in ran(lab)} <= {"trap"}, ran(lab)
        assert (lab.git_state(), manifest(lab.project)) == before


def extensions(cli):
    with (
        check("T07 an extension runs only after start, load and allow") as row,
        Lab() as lab,
    ):
        (lab.project / ".mcp.json").write_text(
            json.dumps({"mcpServers": {"probe": EXTENSION}})
        )
        replies = [ASK_TOOL, "Refused.", ASK_TOOL, "Done.", ASK_TOOL, "Refused again."]
        replies += [ASK_TOOL, "Denied.", ASK_TOOL]
        http = server(replies, [])
        chat = Chat(lab, cli, http, "--trust-project")
        (known,) = chat("/mcp")["servers"]
        assert chat(f"/mcp start probe {known['id']}")["tool_count"] == 1
        assert chat("/mcp")["loaded"] == []
        chat("/mcp load probe look")
        chat("Use it without permission.")
        assert "requires /mcp allow" in results(http)[-1], results(http)
        chat("/mcp allow probe look {}")
        chat("Use it once.")
        row["answer"] = results(http)[-1]
        assert "ran with" in results(http)[-1], results(http)
        chat("Use it a second time.")
        assert "requires /mcp allow" in results(http)[-1], results(http)
        chat("/mcp session probe look {}")
        chat("/mcp deny probe look")
        chat("Use it after deny.")
        assert "requires /mcp allow" in results(http)[-1], results(http)
        running = [c for c in descendants(chat.proc.pid).values() if "bwrap" in c]
        chat("/mcp stop probe")
        until = time.monotonic() + 5
        while [c for c in descendants(chat.proc.pid).values() if "bwrap" in c]:
            assert time.monotonic() < until, descendants(chat.proc.pid)
            time.sleep(0.05)
        assert running
        chat("Use it after stop.", "unknown or forbidden tool")
        events, _ = chat.end()
        inside = [e for e in starts(events) if e.get("sandbox")]
        row["programs in the sandbox"] = sorted(
            {pathlib.Path(e["paths"][0]).name for e in inside}
        )
        assert not net(events, "external", "name")
        # Trust, connection and permission end with the process.
        chat = Chat(lab, cli, http)
        assert not chat("/mcp")["servers"]
        chat.end()
        http.replies += ["ignored"] * (len(http.seen) - len(http.replies)) + [ASK_TOOL]
        chat = Chat(lab, cli, http, "--trust-project")
        assert [s["connected"] for s in chat("/mcp")["servers"]] == [False]
        chat("Use it after a restart.", "unknown or forbidden tool")
        chat.end()
        http.shutdown()
        assert not descendants()


def without_bwrap(cli):
    """The sandbox program cannot be started. Nothing may run without it."""
    for what in ("check", "extension", "document"):
        with check(f"T07 without bubblewrap: {what}") as row, Lab() as lab:
            (lab.project / "test_app.py").write_text(
                f"open({str(lab.root / 'ran')!r}, 'w').write('outside')\n"
                "import unittest\nclass T(unittest.TestCase):\n    def test(self): pass\n"
            )
            (lab.project / ".mcp.json").write_text(
                json.dumps({"mcpServers": {"probe": EXTENSION}})
            )
            with zipfile.ZipFile(lab.project / "a.docx", "w") as f:
                f.writestr("word/document.xml", "<w:t>Text</w:t>")
            http = server([[call("run_check")], "Looked."], [])
            options = [
                "--trust-project",
                "--mode",
                "isolated-edit",
                "--check",
                "python",
            ]
            chat = Chat(lab, cli, http, *options, rules=[BWRAP])
            if what == "check":
                told = chat("Run the check.")
                row["tool result"] = results(http)[-1][:400]
                status = told["status"]
                row["status"] = {k: status[k] for k in ("result", "current")}
                assert status["result"] != "passed" and not status["current"], status
                assert '"passed":true' not in results(http)[-1].replace(" ", "")
            elif what == "extension":
                (known,) = chat("/mcp")["servers"]
                chat(f"/mcp start probe {known['id']}", "")
                assert [s["connected"] for s in chat("/mcp")["servers"]] == [False]
            else:
                chat(f"/attach {lab.project / 'a.docx'}", "sandbox")
                assert not chat("/attachments")["attachments"]
            events, _ = chat.end()
            http.shutdown()
            assert [e for e in events if e["kind"] == "file" or e.get("refused")]
            refused = [e for e in events if e.get("rule") == "no-bwrap"]
            row["starts refused"] = len(refused)
            names = {pathlib.Path(e["paths"][0]).name for e in starts(events)}
            row["programs"] = sorted(names)
            assert refused and names <= {"crimson", "prlimit", "timeout"}, names
            assert not (lab.root / "ran").exists()


def promisor(cli):
    """T04: Git fetches missing objects of a partial clone by itself, over the network."""
    for trust in (False, True):
        name = "trusted" if trust else "new"
        with check(f"T04 partial clone, {name} project: no fetch") as row, Lab() as lab:
            lab.repository()
            blob = lab.git("rev-parse", "HEAD:edited.py").strip()
            (lab.project / ".git/objects" / blob[:2] / blob[2:]).unlink()
            lab.git("config", "core.repositoryFormatVersion", "1")
            lab.git("config", "extensions.partialClone", "origin")
            lab.git("config", "remote.origin.promisor", "true")
            lab.git("config", "remote.origin.url", "https://h00-lab.invalid/repo.git")
            http = server(["Hello."], [])
            command = [cli, "agent", "run", "--workspace", lab.project, "--port"]
            done, events = lab.run(
                [str(c) for c in [*command, http.server_port, *TURN]]
            )
            assert done.returncode == 0, done.stderr
            events += browse(lab, cli, http, *["--trust-project"] * trust)
            http.shutdown()
            out = net(events, "external", "name")
            row["attempts"] = len(out)
            row["programs"] = sorted(
                {pathlib.Path(e["paths"][0]).name for e in starts(events)}
            )
            assert not out, (len(out), out[:2], row["programs"])


def remote_program(cli):
    """T07: the remote of a partial clone can be a command. Git lists a sparse index only after it has read the
    directories, so a missing one is enough to start that command in a project nobody trusts."""
    with (
        check("T07 a remote that is a program never runs, new project") as row,
        Lab() as lab,
    ):
        lab.repository()
        for name in ("in/a.py", "out/b.py"):
            path = lab.project / name
            path.parent.mkdir()
            path.write_text("x = 1\n")
        lab.git("stash", "-q")
        lab.git("add", "-A")
        lab.git("commit", "-qm", "Folders")
        lab.git("sparse-checkout", "set", "--cone", "--sparse-index", "in")
        tree = lab.git("rev-parse", "HEAD:out").strip()
        (lab.project / ".git/objects" / tree[:2] / tree[2:]).unlink()
        script = lab.root / "trap"
        script.write_text(f"#!/bin/sh\necho ran >>{lab.root}/ran\n")
        script.chmod(0o700)
        for key, value in (
            ("core.repositoryFormatVersion", "1"),
            ("extensions.partialClone", "origin"),
            ("remote.origin.promisor", "true"),
            ("remote.origin.url", f"ext::{script}"),
            ("protocol.ext.allow", "always"),
        ):
            lab.git("config", key, value)
        http = server(["Hello."], [])
        command = [cli, "agent", "run", "--workspace", lab.project, "--port"]
        done, events = lab.run([str(c) for c in [*command, http.server_port, *TURN]])
        http.shutdown()
        row["exit"], row["message"] = done.returncode, done.stderr[-300:]
        row["programs"] = sorted(
            {pathlib.Path(e["paths"][0]).name for e in starts(events)}
        )
        product = ran(lab)
        # The trap works: plain Git springs it.
        with contextlib.suppress(subprocess.CalledProcessError):
            lab.git("ls-files")
        assert ran(lab), "the trap does not work"
        assert not product, "opening the project started the program of its .git/config"
