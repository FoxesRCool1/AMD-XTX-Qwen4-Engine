"""Process tests drive the release binary against a scripted endpoint. No model, no GPU."""

import json
import os
import sqlite3
import subprocess
import sys
import tempfile
import unittest
from contextlib import closing
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import common
import fake


def sandboxed(test):
    """Checks need Bubblewrap and user namespaces. Without them the case is blocked, not passed."""
    probe = ["/usr/bin/bwrap", "--unshare-all", "--unshare-user", "--ro-bind", "/", "/", "true"]
    works = Path(probe[0]).exists() and not subprocess.run(probe, capture_output=True, check=False).returncode
    return unittest.skipUnless(works, "BLOCKED: no isolated user namespaces on this runner")(test)


class Case(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.project = self.root / "project"
        self.project.mkdir()
        (self.project / "calc.py").write_text("def add(a, b):\n    return a - b\n")
        self.env = dict(os.environ, AMD_AGENT_HOME=str(self.root / "state"), HOME=str(self.root))
        self.env.pop("AMD_DECISION_ASSETS", None)

    def endpoint(self, reply, **options):
        server = fake.Endpoint(reply, **options)
        self.addCleanup(server.close)
        return server

    def cmd(self, sub, *args, port=None, cli=None):
        line = [cli or common.CLI, "agent", sub, "--workspace", self.project, "--json"]
        if port:
            line += ["--non-stream", "--port", port]
        return [*line, *args]

    def run_agent(self, sub, *args, ok=True, **options):
        p = subprocess.run(self.cmd(sub, *args, **options), env=self.env, capture_output=True,
                           text=True, check=False, timeout=60)
        if ok:
            self.assertEqual(p.returncode, 0, p.stderr)
            return json.loads(p.stdout.splitlines()[-1])["data"]
        return p

    def chat(self, lines, *args, **options):
        p = subprocess.run(self.cmd("chat", *args, **options), env=self.env, capture_output=True,
                           input="\n".join(lines) + "\n", text=True, check=False, timeout=120)
        self.assertEqual(p.returncode, 0, p.stderr)
        return [json.loads(line) for line in p.stdout.splitlines()]

    def events(self, kind):
        (path,) = Path(self.env["AMD_AGENT_HOME"]).rglob("history.sqlite")
        with closing(sqlite3.connect(path)) as db:
            return [json.loads(d) for (d,) in
                    db.execute("select data from events where kind=? order by seq", [kind])]

    def routed(self, mode="bm25", *args):
        return ["--tool-routing", mode, "--tool-catalog", str(common.CATALOG), *args]
