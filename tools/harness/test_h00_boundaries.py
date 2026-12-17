"""MA01. Manifest edges plus locations of direct imports in the agent crate."""

import re
import unittest
from pathlib import Path

import tomllib

ROOT = Path(__file__).resolve().parents[2]
# Existing module boundaries, including optional builds. No crate-wide exemptions.
ALLOWED = {
    "model": "backend/local.rs",  # installed pair discovery
    "server": "backend/local.rs",  # private worker bootstrap
    "decision": "experiments/shadow.rs",  # optional, digest-checked Blink worker
}
IMPLEMENTATIONS = set(ALLOWED) | {
    "gpu",
    "engine",
    "quant",
    "vision",
    "reference",
    "gguf",
    "tokenizer",
    "template",
    "ash",
    "vulkano",
    "wgpu",
}


def edges(manifest, workspace):
    for group in [manifest, *manifest.get("target", {}).values()]:
        for name, spec in group.get("dependencies", {}).items():
            if isinstance(spec, dict) and spec.get("workspace"):
                spec = workspace[name]
            package = spec.get("package", name) if isinstance(spec, dict) else name
            if package in IMPLEMENTATIONS:
                yield name, package


def check(manifest, files, workspace=None):
    problems = []
    for name, package in edges(manifest, workspace or {}):
        if name != package or name not in ALLOWED:
            problems.append(f"Cargo.toml: {name} -> {package}")
    names = "|".join(sorted(IMPLEMENTATIONS))
    # Also catch bare 'use model as x', extern crate, and qualified paths in macros.
    pattern = re.compile(
        rf"\b({names})\s*::|\b(?:use|extern\s+crate)\s+(?:::)?({names})\b"
    )
    for path, text in files.items():
        code = re.sub(r"(?m)^\s*//[^\n]*", "", text)
        for hit in pattern.finditer(code):
            name = hit[1] or hit[2]
            if path != ALLOWED.get(name):
                problems.append(f"{path}: {name}")
    return problems


class Boundaries(unittest.TestCase):
    def test_agent(self):
        agent = ROOT / "crates/agent"
        src = agent / "src"
        files = {
            f.relative_to(src).as_posix(): f.read_text() for f in src.rglob("*.rs")
        }
        self.assertEqual(
            check(
                tomllib.loads((agent / "Cargo.toml").read_text()),
                files,
                tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"][
                    "dependencies"
                ],
            ),
            [],
        )

    def test_workspace_alias(self):
        manifest = {"dependencies": {"driver": {"workspace": True}}}
        inherited = {"driver": {"package": "ash"}}
        self.assertEqual(check(manifest, {}, inherited), ["Cargo.toml: driver -> ash"])

    def test_forbidden_edges(self):
        fixture = tomllib.loads("""
            [target.'cfg(unix)'.dependencies]
            accelerator = { package = "gpu", path = "../gpu", optional = true }
            engine = { path = "../engine" }
        """)
        self.assertEqual(
            check(
                fixture,
                {
                    "runtime.rs": "use model as m; server::startup();",
                    "backend/local.rs": "use model::default_model;",
                    "ui.rs": "use\n decision::Bundle;",
                },
            ),
            [
                "Cargo.toml: accelerator -> gpu",
                "Cargo.toml: engine -> engine",
                "runtime.rs: model",
                "runtime.rs: server",
                "ui.rs: decision",
            ],
        )


if __name__ == "__main__":
    unittest.main()
