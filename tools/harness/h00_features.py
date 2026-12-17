"""Q-T01. Extra builds for h00_suite.py --only style,rust,features,build.

The workspace build unifies dependency features. Check the client in isolation too.
Both tuning and independent prefill take precedence over other switches in CI.
"""

import json
from pathlib import Path
import subprocess
import sys


def matrix(cargo):
    def check(label, package, features=None):
        flags = ["--features", features] if features else []
        return label, cargo("check", "-p", package, "--all-targets", *flags)

    return [
        ("agent-tower", [sys.executable, "-B", str(Path(__file__).resolve())]),
        check("agent-only", "agent"),
        check("cli-only", "cli"),
        check("cli-native", "cli", "native"),
        check("cli-blink-only", "cli", "blink"),
        check("cli-native-blink", "cli", "native,blink"),
        check("cli-demo", "cli", "h20-demo"),
        check("server-decision", "server", "decision"),
        check("server-blink", "server", "blink"),
        check("server-transfer", "server", "transfer-profile"),
        check("moe-trace", "engine", "moe-trace"),
        check("qsa-trace", "engine", "qsa-trace"),
        check("causal-prefill", "engine", "causal-prefill"),
        check("independent-prefill", "engine", "independent-prefill"),
        check("sparse-only", "engine", "xtx-sparse"),
        check("tuning-only", "engine", "kernel-tuning"),
        (
            "all-features",
            cargo(
                "clippy",
                "--workspace",
                "--all-targets",
                "--all-features",
                "--",
                "-D",
                "warnings",
            ),
        ),
    ]


def tower(*flags):
    # Axum always brings a transitive copy. Only a direct edge matters here.
    lines = subprocess.check_output(
        [
            "cargo",
            "tree",
            "--offline",
            "--locked",
            "-p",
            "agent",
            "--depth",
            "1",
            "--prefix",
            "none",
            "-e",
            "normal",
            *flags,
        ],
        text=True,
    ).splitlines()
    return any(line.startswith("tower ") for line in lines)


if __name__ == "__main__":
    direct = {
        "default": tower(),
        "blink": tower("--features", "blink"),
        "native": tower("--features", "native"),
    }
    print(json.dumps(direct))
    if direct != {"default": False, "blink": False, "native": True}:
        sys.exit(
            "agent should depend directly on Tower only for native builds and tests"
        )
