#!/usr/bin/env python3
"""Runs the existing host checks on one build state for todo/2026-12-16-h00.md (steps 03, 16, 27).

  python3 -B tools/harness/h00_suite.py CHECKOUT OUT [--inputs DIR] [--only SET_OR_CHECK,...]

CHECKOUT  a clean checkout of state A, B or C
OUT       new directory: summary.jsonl (one row per command), tests.jsonl (one row per Rust test), logs/
--inputs  checkout that holds refs/, the tensor-dump tools and runs/decision/assets. They are linked,
          never copied. Without them many parity tests return early and Cargo still says `ok`.

Every command gets a private HOME and session directory. Model files come from AMD_ENGINE_MODEL or
~/Downloads and are only read. No GPU, no downloads: Cargo runs offline. Exit 1 if a command failed,
otherwise 3 if an h00 check was open.
"""

import argparse
import json
import os
import pathlib
import re
import subprocess
import sys
import tempfile
import time

from h00_features import matrix

PY = [sys.executable, "-B"]
CARGO = ["--locked", "--offline"]
CONTROL = pathlib.Path(__file__).resolve().with_name("h00_control.py")
BINARIES = ("crimson", "crimson-server")
OPTIONAL = "engine/xtx-sparse,gpu/blocking-wait,engine/causal-prefill,engine/independent-prefill,engine/kernel-tuning"


def cargo(*args):
    return ["cargo", args[0], *CARGO, *args[1:]]


def unittest(folder, pattern="test*.py"):
    return [*PY, "-m", "unittest", "discover", "-v", "-s", folder, "-p", pattern]


# In the order of .github/workflows/ci.yml, then what CI leaves out.
SETS = {
    "style": [
        ("lint-lines", ["tools/lint-lines.sh"]),
        ("fmt", ["cargo", "fmt", "--all", "--check"]),
        (
            "clippy",
            cargo("clippy", "--workspace", "--all-targets", "--", "-D", "warnings"),
        ),
        (
            "check-optional",
            cargo("check", "--workspace", "--all-targets", "--features", OPTIONAL),
        ),
    ],
    "features": matrix(cargo),
    "rust": [
        ("workspace", cargo("test", "--workspace", "--release", "--", "--show-output")),
        (
            "q91b-example",
            cargo(
                "test",
                "--release",
                "-p",
                "engine",
                "--example",
                "q91b",
                "--",
                "--show-output",
            ),
        ),
        (
            "native-blink",
            cargo(
                "test",
                "--release",
                "-p",
                "agent",
                "-p",
                "server",
                "-p",
                "cli",
                "-p",
                "routing",
                "-p",
                "decision",
            )
            + [
                "--features",
                "cli/native,cli/blink,server/blink,routing/blink,cli/h20-demo",
                "--",
                "--show-output",
            ],
        ),
    ],
    "process": [
        ("build", cargo("build", "--release", "-p", "cli", "-p", "server")),
        # From this checkout, because state A does not have it.
        ("lab-control", [*PY, str(CONTROL), "target/release/crimson"]),
        (
            "build-native-blink",
            cargo("build", "--release", "--target-dir", "target/native-blink")
            + ["-p", "cli", "-p", "server"]
            + ["--features", "cli/native,cli/blink,server/blink"],
        ),
        (
            "effects",
            [*PY, str(CONTROL.with_name("h00_effects.py"))]
            + [f"target/release/{n}" for n in BINARIES]
            + ["--blink", *(f"target/native-blink/release/{n}" for n in BINARIES)],
        ),
        (
            "user-work",
            [*PY, str(CONTROL.with_name("h00_work.py")), "target/release/crimson"],
        ),
        (
            "session-store",
            [*PY, str(CONTROL.with_name("h00_store.py")), "target/release/crimson"]
            # Clients of older commits, see docs/harness/h00-06/session-store.md. OPEN without them.
            + ["--old", "target/old"],
        ),
        (
            "processes",
            [*PY, str(CONTROL.with_name("h00_run.py")), "target/release/crimson"]
            # The full ten minutes are measured separately, see docs/harness/h00-06/processes.md.
            + ["--seconds", "60"],
        ),
        (
            "queue",
            [*PY, str(CONTROL.with_name("h00_queue.py")), "target/release/crimson"],
        ),
        ("integrity-fast", [*PY, "tools/integrity/fast.py"]),
        ("architecture", [*PY, "tools/harness/test_h00_architecture.py"]),
        ("storage-upgrade", [*PY, "tools/harness/test_h00_storage.py"]),
        ("storage-missing", [*PY, "tools/harness/test_cli.py",
                             "TestAgent.test_empty_workspace_cannot_replace_lost_packed_history"]),
        (
            "cli-status",
            [
                *PY,
                str(CONTROL.with_name("h00_status.py")),
                "target/release/crimson",
                "target/release/crimson-server",
                "--portable",
            ],
        ),
        ("cli-controls", [*PY, "tools/cli/controls.py"]),
        ("cli-terminal", [*PY, "tools/cli/terminal.py"]),
        ("h20-routes-hash", ["sha256sum", "-c", "tools/harness/h20_routes.sha256"]),
        ("h20-scorer", unittest("tools/harness", "test_h20*.py")),
        ("cli-retention", [*PY, "tools/harness/test_cli.py", "-k", "test_retention_"]),
        ("cli-dashboards", [*PY, "tools/cli/dashboards.py"]),
        ("cli-interactive", [*PY, "tools/cli/interactive.py"]),
        ("cli-h20", [*PY, "tools/cli/h20.py"]),
        ("h20-client", [*PY, "tools/harness/h20_client_test.py"]),
        ("h20-order", [*PY, "tools/harness/h20_order.py"]),
        ("h20-compaction", [*PY, "tools/harness/h20_compaction.py"]),
        (
            "live-safety",
            [
                *PY,
                str(CONTROL.with_name("h00_live_safety.py")),
                "target/release/crimson",
            ],
        ),
        (
            "h20-oracle",
            [*PY, "tools/harness/h20_oracle.py", "--fixture", "--sizes", "4096"],
        ),
        ("cli-regressions", [*PY, "tools/cli/regressions.py"]),
        ("cli-extensions", [*PY, "tools/cli/extensions.py"]),
        ("tune", unittest("tools/tune")),
        ("multiagent", unittest("tools/multiagent")),
        ("soak", [*PY, "-I", "tools/test_soak.py"]),
        ("harness-all", unittest("tools/harness")),
        ("long-quality", unittest("tools", "test_l*.py")),
        ("needle", [*PY, "-I", "tools/test_needle.py"]),
        ("rdna3", unittest("tools/rdna3")),
        (
            "build-decision",
            cargo(
                "build", "--release", "-p", "decision", "--features", "decision/blink"
            ),
        ),
        ("decision", ["@decision", *unittest("tools/decision/tests")[1:]]),
        ("build-routing", cargo("build", "--release", "-p", "cli", "-p", "routing")),
        ("tool-routing", ["tools/tool-routing/run", "test", "--suite", "all"]),
        (
            "build-demo",
            cargo("build", "--release", "-p", "cli", "--features", "cli/h20-demo"),
        ),
        ("h20-git-demo", [*PY, "tools/cli/h20_git.py"]),
        (
            "build-blink",
            cargo("build", "--release", "-p", "cli", "--features", "cli/blink"),
        ),
        ("cli-blink", [*PY, "tools/harness/test_cli.py", "-k", "shadow"]),
        ("build-again", cargo("build", "--release", "-p", "cli")),
    ],
}

# Optional inputs of single checks, relative to --inputs. A missing one leaves its tests skipped.
# The Blink bundle must not reach `harness-all`: with it set, that test needs the Blink build.
EXTRA = {
    "cli-blink": ("HARNESS_DIAGNOSTIC", "runs/decision/harness/diagnostic"),
    "tool-routing": ("R0_CLI", "runs/tool-routing/bin/r0-cli"),
}

SKIP = re.compile(
    r"\b(?:absent|not found|no oracle|no text logits|missing shards|no span cache)\b.*skipped|, skipped$"
)


def link(checkout, inputs):
    """Links single entries: the ignore rules match the directories `refs/` and `runs/decision/`."""
    wanted = [("refs", p.name) for p in sorted((inputs / "refs").iterdir())]
    wanted += [
        ("tools/tensor-dump", n)
        for n in (
            "tensor-dump",
            "tensor-dump-vk",
            "mtp-dump",
            "vision-dump",
            "dflash-dump",
        )
    ]
    wanted += [("runs/decision", "assets"), ("runs/decision", "diagnostic")]
    for folder, name in wanted:
        source, target = inputs / folder / name, checkout / folder / name
        if source.exists() and not target.is_symlink() and not target.exists():
            target.parent.mkdir(parents=True, exist_ok=True)
            target.symlink_to(source)


def rust_tests(text):
    """Pairs each test with its result and the output that --show-output prints afterwards."""
    binary, rows, output, current = "", {}, {}, None
    for line in text.split("\n"):
        line = line.rstrip()
        if m := re.match(
            r"\s+(?:Running|Doc-tests) (?:unittests |tests/)?(\S+)(?: \((.+)\))?", line
        ):
            binary, current = (
                re.sub(r"-[0-9a-f]{16}$", "", pathlib.Path(m[2] or m[1]).name)
                + ":"
                + m[1],
                None,
            )
        elif m := re.match(
            r"test (.+?)(?: - should panic)? \.\.\. (ok|FAILED|ignored)", line
        ):
            rows[(binary, m[1])] = m[2]
        elif m := re.match(r"---- (.+?) (?:stdout|stderr) ----$", line):
            current = (binary, m[1])
        elif current:
            output.setdefault(current, []).append(line)
    result = []
    for key, state in rows.items():
        notes = [x for x in output.get(key, []) if SKIP.search(x)]
        result.append(
            {
                "binary": key[0],
                "test": key[1],
                "result": "skipped" if state == "ok" and notes else state,
                "note": notes[:1],
            }
        )
    return result


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("checkout", type=pathlib.Path)
    parser.add_argument("out", type=pathlib.Path)
    parser.add_argument("--inputs", type=pathlib.Path)
    parser.add_argument("--only", default=",".join(SETS))
    args = parser.parse_args()
    checkout = args.checkout.resolve()
    git = ["git", "-C", str(checkout)]
    if subprocess.run(
        [*git, "status", "--porcelain"], capture_output=True, text=True, check=False
    ).stdout:
        sys.exit(f"{checkout} has uncommitted changes")
    commit = subprocess.run(
        [*git, "rev-parse", "HEAD"], capture_output=True, text=True, check=False
    ).stdout.strip()
    logs = args.out.resolve() / "logs"
    logs.mkdir(parents=True)
    if args.inputs:
        link(checkout, args.inputs.resolve())
    home = pathlib.Path.home()
    model = os.environ.get(
        "AMD_ENGINE_MODEL",
        str(home / "Downloads/Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf"),
    )
    every = [
        (name, label, command)
        for name, checks in SETS.items()
        for label, command in checks
    ]
    chosen = args.only.split(",")
    selected = [x for x in every if x[0] in chosen or x[1] in chosen]
    if missing := [c for c in chosen if not any(c in x[:2] for x in every)]:
        sys.exit(f"unknown set or check: {', '.join(missing)}")
    failed = left_open = 0
    with (
        (args.out / "summary.jsonl").open("w") as summary,
        (args.out / "tests.jsonl").open("w") as tests,
    ):
        for name, label, command in selected:
            with tempfile.TemporaryDirectory(prefix="h00-") as private:
                env = {
                    "PATH": os.environ["PATH"],
                    "LANG": os.environ.get("LANG", "C.UTF-8"),
                    "TERM": "xterm-256color",
                    "HOME": private,
                    "TMPDIR": private,
                    "AMD_AGENT_HOME": private + "/agent",
                    "CARGO_HOME": os.environ.get("CARGO_HOME", str(home / ".cargo")),
                    "RUSTUP_HOME": os.environ.get("RUSTUP_HOME", str(home / ".rustup")),
                    "CARGO_NET_OFFLINE": "true",
                    "CARGO_TERM_COLOR": "never",
                    "AMD_ENGINE_LLAMA_REF": str(home / "llama.cpp-qwen4/build-ref"),
                    "AMD_DECISION_ASSETS": str(checkout / "runs/decision/assets"),
                }
                python = sys.executable
                if args.inputs:
                    env["AMD_ENGINE_MODEL"] = model
                    if label in EXTRA and (args.inputs / EXTRA[label][1]).exists():
                        key, place = EXTRA[label]
                        env[key] = str((args.inputs / place).resolve())
                    # Its tests need NumPy and scikit-learn from the training environment.
                    own = args.inputs.resolve() / "target/decision-env/bin/python"
                    python = str(own) if own.exists() else python
                if command[0] == "@decision":
                    command = [python, *command[1:]]
                    env["PYTHONPATH"] = "tools/decision"
                start = time.monotonic()
                log = logs / f"{label}.log"
                with log.open("wb") as out:
                    code = subprocess.run(
                        command,
                        check=False,
                        cwd=checkout,
                        env=env,
                        stdin=subprocess.DEVNULL,
                        stdout=out,
                        stderr=out,
                    ).returncode
                seconds = round(time.monotonic() - start, 1)
            text = log.read_text(errors="replace")
            row = {
                "commit": commit,
                "set": name,
                "check": label,
                "exit": code,
                "seconds": seconds,
            }
            if "cargo" in command and "test" in command:
                found = rust_tests(text)
                for test in found:
                    tests.write(
                        json.dumps({"check": label, **test}, ensure_ascii=False) + "\n"
                    )
                row["rust"] = {
                    s: sum(t["result"] == s for t in found)
                    for s in ("ok", "skipped", "FAILED", "ignored")
                }
            if ran := re.findall(r"^Ran (\d+) tests?", text, re.MULTILINE):
                skipped = re.findall(r"skipped=(\d+)", text)
                row["python"] = {
                    "ran": sum(map(int, ran)),
                    "skipped": sum(map(int, skipped)),
                }
            row["command"] = " ".join(
                c.replace(sys.executable, "python3").replace(str(home), "~")
                for c in command
            )
            summary.write(json.dumps(row, ensure_ascii=False) + "\n")
            summary.flush()
            # The h00 checks end with 3 if something could not run here: open, and never passed.
            open_here = code == 3 and "h00_" in " ".join(command)
            failed += code != 0 and not open_here
            left_open += open_here
            print(
                f"{'ok  ' if code == 0 else 'OPEN' if open_here else 'FAIL'} {label} {seconds}s {row.get('rust') or row.get('python') or ''}",
                flush=True,
            )
    dirty = subprocess.run(
        [*git, "status", "--porcelain"], capture_output=True, text=True, check=False
    ).stdout
    if dirty:
        print(f"the run changed the checkout:\n{dirty}", file=sys.stderr)
    sys.exit(1 if failed or dirty else 3 if left_open else 0)


if __name__ == "__main__":
    main()
