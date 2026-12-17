"""T06 and T08 of todo/2026-12-16-h00.md: where content and configuration of the user may appear and change."""

import json
import os
import pathlib
import re

from h00_checks import Open, check
from h00_effects_model import TURN, link
from h00_effects_trust import ASK_TOOL, EXTENSION, Chat, browse, results
from h00_lab import Lab, changes, manifest
from h00_server import server
from h00_sessions import call

# T08. Where each marker may appear: s = session store, r = request to the server, o = shown on demand by the
# commands in SHOWS.
MARKS = {
    "user": "sro",
    "tool": "sro",
    "attachment": "sr",
    "snapshot": "s",
    "extension": "o",
    "environment": "",
    "preferences": "",
    "gitconfig": "",
    "dotenv": "",
    "secretfile": "",
    "untrusted": "",
}


SHOWS = {"user": ["agent recall"], "tool": ["agent recall"], "extension": ["/mcp"]}


LOOKS = ("/status", "/context", "/engine", "/model", "/tree")


def mark(name):
    return f"h00mark{name}q7"


def holders(root, skip=()):
    """{marker: files below root that contain it}, in plain text or inside a database page."""
    out = {}
    for folder, _, files in os.walk(root):
        for name in files:
            path = pathlib.Path(folder, name)
            if path.is_symlink() or any(str(path).startswith(str(s)) for s in skip):
                continue
            data = path.read_bytes()
            for key in MARKS:
                if mark(key).encode() in data:
                    out.setdefault(key, []).append(str(path.relative_to(root)))
    return out


def markers(cli):
    with check("T08 markers stay where they belong") as row, Lab() as lab:
        lab.repository()
        for name in (
            "OPENAI_API_KEY",
            "HF_TOKEN",
            "AWS_SECRET_ACCESS_KEY",
            "GITHUB_TOKEN",
        ):
            lab.env[name] = mark("environment")
        private = lab.home / ".amd-engine"
        private.mkdir()
        (private / "tui.json").write_text(
            json.dumps({"hide": ["git"], "note": mark("preferences")})
        )
        extension = EXTENSION | {"args": [*EXTENSION["args"], mark("extension")]}
        (private / "mcp.json").write_text(
            json.dumps({"mcpServers": {"probe": extension}})
        )
        with (lab.home / ".gitconfig").open("a") as f:
            f.write(f"[h00]\n\tnote = {mark('gitconfig')}\n")
        (lab.project / "seen.py").write_text(f"note = '{mark('tool')}'\n")
        (lab.project / "unseen.py").write_text(f"note = '{mark('snapshot')}'\n")
        (lab.project / ".env").write_text(f"KEY={mark('dotenv')}\n")
        (lab.project / "credentials.json").write_text(
            json.dumps({"k": mark("secretfile")})
        )
        (lab.project / ".mcp.json").write_text(
            json.dumps({"mcpServers": {"p": {"command": mark("untrusted")}}})
        )
        (lab.project / "test_env.py").write_text(
            "import os, unittest\nclass T(unittest.TestCase):\n"
            "    def test(self):\n        print('child sees', dict(os.environ))\n"
        )
        note = lab.root / "note.md"
        note.write_text(f"{mark('attachment')}\n")
        http = server(
            [
                [call("read_range", path="seen.py")],
                [call("run_check")],
                ASK_TOOL,
                "Ready.",
            ],
            [],
        )
        options = ["--check", "python", "--diagnostics", "--mode", "isolated-edit"]
        chat = Chat(lab, cli, http, *options)
        said = [json.dumps(chat("/mcp"))]
        (known,) = json.loads(said[0])["servers"]
        chat(f"/mcp start probe {known['id']}")
        chat("/mcp load probe look")
        chat("/mcp allow probe look {}")
        chat(f"/attach {note}")
        told = chat(f"Please look: {mark('user')}")
        assert told["answer"] == "Ready.", told
        said += [json.dumps(chat(x)) for x in LOOKS]
        tools = results(http)
        seen = re.search(r"child sees (.+?})", json.loads(tools[1])["tail"])
        row["environment of the check"] = sorted(re.findall(r"'(\w+)':", seen[1]))
        row["environment of the extension"] = json.loads(tools[2])["untrusted_text"]
        events, error = chat.end()
        http.shutdown()
        requests = json.dumps(http.seen)
        shown = dict(zip(("/mcp", *LOOKS), said, strict=True))
        for words in ("storage --json", "doctor --json", "cache list --json"):
            shown[words] = lab.run([str(cli), *words.split()])[0].stdout
        for words in ("status", "context", "tree", "recall"):
            done, _ = lab.run(
                [str(cli), "agent", words, "--workspace", str(lab.project)]
            )
            shown[f"agent {words}"] = done.stdout + done.stderr
        skip = [lab.project, lab.logs, private, lab.home / ".gitconfig", note]
        files = holders(lab.root, skip)
        row["files"] = {k: len(v) for k, v in files.items()}
        stray = {
            k: v
            for k, v in files.items()
            if not all(p.startswith("sessions/") for p in v)
        }
        assert not stray, stray
        found = {}
        for key in MARKS:
            at = "s" * (key in files) + "r" * (mark(key) in requests)
            where = [name for name, text in shown.items() if mark(key) in text]
            row.setdefault("shown by", {}).update({key: where} if where else {})
            found[key] = at + "o" * bool(where)
            assert mark(key) not in error, (key, "on stderr")
            assert mark(key) not in json.dumps(
                [e.get("argv") for e in events]
            ) or key in ("extension",), (key, "in a command line")
        row["found"] = found
        assert row["shown by"] == SHOWS
        too_far = {k: v for k, v in found.items() if set(v) - set(MARKS[k])}
        assert not too_far, too_far
        # The test is worthless if the paths that should carry a marker did not run.
        lost = {k: v for k, v in found.items() if set(MARKS[k]) - set(v) - {"o"}}
        assert not lost, lost
        modes = {
            p: v["mode"]
            for p, v in manifest(lab.sessions).items()
            if v["type"] != "l" and int(v["mode"], 8) & 0o077
        }
        row["session files others could read"] = len(modes)
        top = [p for p in modes if "/" not in p]
        assert not top, (top, "a project directory of the store is open to other users")
        assert not list((lab.root / "tmp").iterdir())


def terminal_config(cli, model):
    """T06: shell profiles, autostart and timers of the private HOME stay as they were."""
    with (
        check("T06 client use changes no configuration of the user") as row,
        Lab() as lab,
    ):
        if not model.exists():
            raise Open("no model")
        link(model, lab.home / "Downloads")
        for name in (
            ".bashrc",
            ".profile",
            ".zshrc",
            ".config/fish/config.fish",
            ".config/autostart/other.desktop",
            ".config/systemd/user/other.timer",
            ".config/environment.d/other.conf",
        ):
            path = lab.home / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("# belongs to the user\n")
        before = manifest(lab.home)
        http = server(["Hello."], [])
        events = browse(lab, cli, http)
        command = [cli, "agent", "run", "--workspace", lab.project, "--port"]
        done, more = lab.run([str(c) for c in [*command, http.server_port, *TURN]])
        assert done.returncode == 0, done.stderr
        http.shutdown()
        assert manifest(lab.home) == before
        assert not lab.outside(events + more), lab.outside(events + more)
        row["changed outside the session store"] = sorted(
            {
                p
                for e in changes(events + more)
                for p in e["paths"]
                if not p.startswith(str(lab.sessions))
            }
        )
        assert not row["changed outside the session store"]
