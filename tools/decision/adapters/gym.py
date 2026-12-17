"""SWE-Gym only. Fresh offline environments for work and grading."""

import contextlib
import re
import shlex
import subprocess
import sys
import time

from common import GYM, ROOT, checksum

UPSTREAM = ROOT / "target/decision-gym"
ARCHIVE = "c00041d9db471ac5179e8d4f3976c2022e700478c3ddd4d386fc65a1a8ad09e9"
ACTIVATE = "source /opt/miniconda3/bin/activate testbed && cd /testbed && "
DOCKER = [
    "docker",
    "run",
    "--pull=never",
    "--network=none",
    "--cap-drop=ALL",
    "--security-opt=no-new-privileges",
    "--pids-limit=256",
    "--memory=6g",
    "--memory-swap=6g",
    "--cpus=4",
    "--no-healthcheck",
    "--log-driver=none",
    "--ulimit",
    "fsize=268435456:268435456",
    "-w",
    "/testbed",
    "--entrypoint=/bin/bash",
]


def docker(args, timeout=60, data=None, check=True):
    return subprocess.run(args, input=data, capture_output=True, timeout=timeout, check=check)


@contextlib.contextmanager
def sandbox(image, base_commit, clean=True, lifetime=600):
    if not re.fullmatch(r"xingyaoww/sweb\.eval\.x86_64\.[a-z0-9_.-]+@sha256:[0-9a-f]{64}", image):
        raise ValueError("unapproved image")
    if lifetime not in (600, 1200):
        raise ValueError("invalid container lifetime")
    cid = docker([*DOCKER, "-d", image, "-c", f"exec sleep {lifetime}"]).stdout.decode().strip()
    if not re.fullmatch("[0-9a-f]{64}", cid):
        raise ValueError("bad container id")
    try:

        def execute(cmd, timeout=30, data=None, check=True):
            return docker(["docker", "exec", "-i", cid, "bash", "-c", cmd], timeout, data, check)

        execute(
            "test ! -e /var/run/docker.sock && test ! -e /grader && test ! -e /runs/decision && "
            "test ! -e " + shlex.quote(str(ROOT / "Cargo.toml"))
        )
        got = execute("git rev-parse HEAD").stdout.decode().strip()
        if got != base_commit:
            raise RuntimeError("incorrect base commit")
        if clean:
            # Remove unreachable objects, refs, remotes, and embedded submodule histories.
            execute("""set -e
find /testbed -name .git -prune -exec rm -rf -- {} +
rm -f /root/.bash_history /root/.gitconfig /setup_repo.sh /root/setup_repo.sh
git init -q
git add -f -A
git -c user.email=agent@localhost -c user.name=agent commit --no-verify -qm base
test "$(git rev-list --all --count)" = 1
test -z "$(git remote)"
""")
        yield execute
    finally:
        docker(["docker", "rm", "-f", "-v", cid])


def patch(execute):
    p = execute("git add -A && git diff --cached --no-ext-diff --binary HEAD | head -c 1048577")
    if len(p.stdout) > 1048576:
        raise ValueError("oversized diff")
    return p.stdout


def tool(execute, name, args, timeout, size):
    if name not in ("read", "search", "patch", "terminal") or not isinstance(args, dict):
        raise ValueError("unsupported tool")
    field = {"read": "path", "search": "pattern", "patch": "diff", "terminal": "command"}[name]
    value = args[field]
    if not isinstance(value, str) or "\0" in value or len(value) > 60000:
        raise ValueError("invalid arguments")
    cmd = {
        "read": "cat -- " + shlex.quote(value),
        "search": "git grep -n -F -- " + shlex.quote(value),
        "patch": "git apply --whitespace=nowarn -",
        "terminal": value,
    }[name]
    # The untrusted command is always a single argument to bash INSIDE this container.
    bounded = (
        "set -o pipefail; ( "
        + ACTIVATE
        + f"timeout {max(1, int(timeout) - 1)} bash -c "
        + shlex.quote(cmd)
        + " ) 2>&1 | head -c "
        + str(size + 1)
    )
    p = execute(bounded, timeout=timeout, data=value.encode() if name == "patch" else None, check=False)
    truncated = len(p.stdout) > size
    # head can close the pipe early. Only the two fixed read-only producers
    # may report this as a successful partial result. Preserve arbitrary exits.
    code = p.returncode
    if truncated and code == 141 and name in ("read", "search"):
        code = 0
    return code, p.stdout[:size].decode(errors="replace") + (
        "\n[truncated]" if truncated else ""
    )


def grade(task, image, diff):
    """Use upstream commands, test patch, parsers and resolution rule, on a fresh prebuilt image."""
    if checksum(UPSTREAM / "upstream.tar.gz") != ARCHIVE:
        raise ValueError("grader hash mismatch")
    sys.path.insert(0, str(UPSTREAM))
    from swebench.harness.grading import get_eval_tests_report, get_resolution_status
    from swebench.harness.log_parsers import MAP_REPO_TO_PARSER
    from swebench.harness.test_spec import make_test_command

    start = time.monotonic()
    with sandbox(image, task["base_commit"], clean=False) as execute:
        if diff:
            apply = execute("git apply --whitespace=nowarn -", data=diff, check=False)
            if apply.returncode:
                return {
                    "valid": True,
                    "resolved": False,
                    "regressions": None,
                    "reason": "unappliable",
                    "grader": GYM,
                }
        paths = re.findall(r"^--- a/(.*)$", task["test_patch"], re.MULTILINE)
        if paths:
            execute("git checkout HEAD -- " + shlex.join(paths))
        execute("git apply -", data=task["test_patch"].encode())
        cmd = make_test_command(task)
        result = execute(
            "set -o pipefail; (" + ACTIVATE + cmd + ") 2>&1 | head -c 16000000", timeout=180, check=False
        )
        log = result.stdout.decode(errors="replace")
        tests = MAP_REPO_TO_PARSER[task["repo"].lower()](log)
        report = get_eval_tests_report(tests, task)
        valid = (
            result.returncode in (0, 1) and bool(tests) and any(t in tests for t in task["FAIL_TO_PASS"])
        )
        return {
            "valid": valid,
            "resolved": valid and get_resolution_status(report) == "RESOLVED_FULL",
            "regressions": len(report["PASS_TO_PASS"]["failure"]),
            "grader": GYM,
            "exit": result.returncode,
            "tests": len(tests),
            "seconds": time.monotonic() - start,
            "reason": None if valid else "grader or collection failure",
        }


def controls(task, image):
    return [grade(task, image, b""), grade(task, image, task["patch"].encode())]
