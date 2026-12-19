"""Model-free startup, runtime edges and negative controls for H00 Q-T02/03/06/09."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import tomllib
import unittest

ROOT = Path(__file__).resolve().parents[2]
CLI = Path(os.getenv("HARNESS_CLI", ROOT / "target/release/crimson")).resolve()
SERVER = Path(os.getenv("HARNESS_SERVER", ROOT / "target/release/crimson-server")).resolve()


def runtime_deps(manifest):
    """Include optional and target-specific edges, exclude build and test dependencies."""
    groups = [manifest, *manifest.get("target", {}).values()]
    return {dep.get("package", name) if isinstance(dep, dict) else name
            for group in groups for name, dep in group.get("dependencies", {}).items()}


def violations(root):
    forbidden = {"agent", "cli", "server", "axum", "hyper", "crossterm"}
    return {name: sorted(edges) for name in ("engine", "gpu", "model", "quant")
            if (edges := runtime_deps(tomllib.loads(
                (root / "crates" / name / "Cargo.toml").read_text())) & forbidden)}


class Architecture(unittest.TestCase):
    def test_direction(self):
        self.assertEqual(violations(ROOT), {})
        with tempfile.TemporaryDirectory() as td:
            fixture = Path(td)
            for crate in ("engine", "gpu", "model", "quant"):
                manifest = Path("crates", crate, "Cargo.toml")
                (fixture / manifest).parent.mkdir(parents=True)
                shutil.copyfile(ROOT / manifest, fixture / manifest)
            with (fixture / "crates/engine/Cargo.toml").open("a") as out:
                out.write('\n[target.\'cfg(unix)\'.dependencies]\nui = {package="agent",path="../agent"}\n')
            self.assertEqual(violations(fixture), {"engine": ["agent"]})

    def test_length(self):
        with tempfile.TemporaryDirectory() as td:
            fixture = Path(td)
            subprocess.run(["git", "init", "-q", td], check=True)
            (fixture / "tools").mkdir()
            (fixture / "tools/lint-lines.baseline").touch()
            shutil.copy(ROOT / "tools/lint-lines.sh", fixture / "tools")
            for n, expected in [(400, 0), (401, 1)]:
                (fixture / "probe.rs").write_text("// probe\n" * n)
                p = subprocess.run(["tools/lint-lines.sh"], cwd=fixture, capture_output=True)
                self.assertEqual(p.returncode, expected, p.stdout + p.stderr)
                if expected:
                    self.assertIn(b"probe.rs: 401 lines", p.stdout)

    def test_unclosed_literal(self):
        code = """from h00_duplicates import tokens
quote = '"' * 3
assert tokens(quote+'abc\\ndef'+quote,True) == [('S',1)]
assert tokens(quote + ('a\\n'*5000), False)
"""
        subprocess.run([sys.executable, "-B", "-c", code], cwd=Path(__file__).parent,
                       check=True, timeout=5)

    def test_budget_contract(self):
        # The independent expected vector must reject a copied or changed policy.
        def verify(text):
            self.assertIn("pub const MAX_OUTPUT: u64 = 262_144;", text)
        source = (ROOT / "crates/agent/src/budget.rs").read_text()
        verify(source)
        with self.assertRaises(AssertionError):
            verify(source.replace("262_144", "32_768"))
        for file in ("invocation/validate.rs", "control.rs", "control/native.rs", "route/native.rs"):
            text = (ROOT / "crates/agent/src" / file).read_text()
            self.assertIn("budget::MAX_OUTPUT", text, file)


class Startup(unittest.TestCase):
    def test_offline(self):
        with tempfile.TemporaryDirectory() as td:
            home = Path(td)
            project = home / "project"
            project.mkdir()
            env = dict(HOME=td, PATH=os.defpath, AMD_AGENT_HOME=str(home / "state"))
            def run(binary, command, status=0):
                result = subprocess.run([binary, *command.split()], capture_output=True,
                                        text=True, env=env, cwd=project, timeout=10)
                self.assertEqual(result.returncode, status, (command, result.stderr))
                return result
            for command, error in [
                ("agent run --seconds 0", "invalid budget"),
                ("agent chat --port", "missing option value"),
                ("agent status --port 1 --port 2", "duplicate option --port"),
                ("agent run --ctx 16384", "pass engine options to the HTTP server"),
                ("agent chat --per-call 262145", "invalid budget"),
            ]:
                self.assertEqual(run(CLI, command, 2).stderr.strip(), "crimson: " + error)
            for command, error in [
                ("--port 1 --port 2", "duplicate --port"),
                ("--offline --host 0.0.0.0", "requires a numeric loopback listener"),
                ("--print-config --model missing.gguf", "cannot open"),
                ("--no-such", "unknown argument"),
            ]:
                self.assertIn(error, run(SERVER, command, 2).stderr)
            self.assertIn("crimson-server", run(SERVER, "--version").stdout)
            self.assertFalse((home / "state").exists())
            run(CLI, "agent pin note --json")
            data = json.loads(run(CLI, "agent status --json --offline --port 1").stdout)
            self.assertEqual(set(data), {"schema", "session", "commit", "branch", "data"})
            self.assertEqual((data["schema"], data["session"], data["branch"]), (1, "default", "main"))
            self.assertEqual(data["data"]["index_reads"], 1)


if __name__ == "__main__":
    unittest.main()
