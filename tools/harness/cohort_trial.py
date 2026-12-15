"""One real CLI turn and its private evidence. The verifier never enters the turn."""

import json
import re
import subprocess
import threading
import time
import urllib.request
from contextlib import nullcontext
from pathlib import Path

import h12_matrix as matrix
import quality as q
from census_history import database
from cohort_tasks import SEED
from session_state import saved

FAILURE = (86, "Tool failed. Retry or use another operation.")
KV_HOT = 65536
# Git also dates the temporary commits created by a tool's git stash.
GIT_TIME = "2000-01-01T00:00:00Z"
PIPE_ENV = {
    "PYTHONDONTWRITEBYTECODE": "1",
    "GIT_AUTHOR_DATE": GIT_TIME,
    "GIT_COMMITTER_DATE": GIT_TIME,
}


# Only in the newly created, offline Gym sandbox. A clock in the synthetic
# commit changes git log, which feeds the next model prompt. Keep one root.
STABLE_BASE = """set -e
test "$(git rev-list --all --count)" = 1
test -z "$(git remote)"
tree=$(git rev-parse HEAD^{tree})
export GIT_AUTHOR_DATE=2000-01-01T00:00:00Z GIT_COMMITTER_DATE=2000-01-01T00:00:00Z
git -c user.email=agent@localhost -c user.name=agent commit --amend --reset-author --no-verify -qm base
test "$(git rev-parse HEAD^{tree})" = "$tree"
git reflog expire --expire=all --all
git prune --expire=now
"""


def summary(match):
    line = match[0]
    plain = re.sub(r"\x1b\[[\d;]*m", "", line).strip("= ")
    counts = (
        r"\d+ (?:passed|failed|skipped|errors?|warnings?|deselected|xfailed|xpassed)"
    )
    timed = re.fullmatch(
        rf"(Ran \d+ tests?|no tests ran|{counts}(?:, {counts})*) in [\d.]+s", plain
    )
    return timed[1] if timed else line


def visible(tool, args, text):
    # The unmodified string stays in pipe.json. Don't rewrite source returned by
    # read, search or plain file display commands.
    if tool != "terminal":
        return text
    command = args["command"]
    if re.search(r"\bpython(?:3(?:\.\d+)?)?\b", command):
        text = re.sub(
            r"(?m)^\[\d{4}-\d\d-\d\d \d\d:\d\d:\d\d,\d{3}\](?=\[)", "[time]", text
        )
        text = re.sub(
            r"<(function [\w.<>]+|[\w.]+ object) at 0x[0-9a-f]{9,16}>",
            r"<\1>",
            text,
        )
        text = re.sub(
            r"(?m)^(LOG:\s+Build finished) in [\d.]+ seconds(?= with \d+ modules)",
            r"\1",
            text,
        )
    if re.search(r"\b(?:unittest|pytest)\b", command):
        text = re.sub(
            r"(?m)^(?:[\d.]+s (?:call|setup|teardown)\s+.*::.*|"
            r"\(\d+ durations? < [\d.]+s hidden\..*?\))\n?",
            "",
            text,
        )
        clean = re.sub(r"(?m)^.* in [0-9.]+s.*$", summary, text)
        if clean != text and re.search(r"\bpytest\b", command):
            # Parallel workers finish out of order. Drop progress only if
            # the result counts are available. Keep all diagnostics.
            clean = re.sub(r"(?m)^[.sExXF]+ +\[ *\d{1,3}%\]\n", "", clean)
        text = clean
    return text


def tool(execute, request, size, number, fault):
    if fault and number % 3 == 0:
        return FAILURE

    def uncached(command, **kwargs):
        # A same-size edit in one timestamp tick can load an obsolete .pyc.
        # Apply this inside the offline container, including nested test runs.
        settings = " ".join(f"{key}={value}" for key, value in PIPE_ENV.items())
        return execute(f"export {settings} && {command}", **kwargs)

    try:
        return q.gym.tool(uncached, request["tool"], request["args"], 30, size)
    except subprocess.TimeoutExpired:
        return 124, "Tool timed out."


def invoke(dest, binary, prompt, limits, execute, fault, extra=()):
    project = dest / "project"
    project.mkdir()
    flags = (
        ["--task-pipe"] if execute else ["--mode", "isolated-edit", "--check", "python"]
    )
    if not execute:
        (project / "solution.py").touch()
    cmd = [
        binary,
        "agent",
        "run",
        "--workspace",
        project,
        "--json",
        "--backend",
        "http",
        "--port",
        "18971",
        "--stable-tool-results",
        "--effort",
        "high",
        "--seed",
        str(SEED),
        "--tokens",
        str(limits["generated"]),
        "--seconds",
        str(limits["seconds"]),
        "--per-call",
        str(limits["call"]),
        "--rounds",
        str(limits["rounds"]),
        *flags,
        *extra,
        "--",
        prompt,
    ]
    state = dest / "state"
    raw = []
    with (
        (dest / "stderr").open("xb") as err,
        (dest / "output").open("x") as log,
        subprocess.Popen(
            cmd,
            env={"AMD_AGENT_HOME": str(state.resolve())},
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=err,
            text=True,
        ) as child,
    ):
        timer = threading.Timer(limits["seconds"] + 60, child.kill)
        timer.start()
        try:
            for line in child.stdout:
                log.write(line)
                event = json.loads(line)
                if "tool" not in event:
                    continue
                if not execute:
                    raise ValueError("unexpected task pipe")
                code, text = tool(
                    execute, event, limits["tool_bytes"], len(raw) + 1, fault
                )
                raw.append([event, code, text])
                response = {
                    "id": event["id"],
                    "exit": code,
                    "output": visible(event["tool"], event["args"], text),
                }
                print(json.dumps(response), file=child.stdin, flush=True)
            status = child.wait()
        finally:
            timer.cancel()
            if child.poll() is None:
                child.kill()
    if not execute and (
        list(project.iterdir()) != [project / "solution.py"]
        or (project / "solution.py").read_bytes()
    ):
        raise RuntimeError("original workspace changed")
    q.write(dest / "pipe.json", raw)
    return status


def extract(path, execute, gym):
    if gym:
        return q.gym.patch(execute)
    if execute:
        p = execute(
            "test -f solution.py && test ! -L solution.py && head -c 65537 solution.py",
            check=False,
        )
        return p.stdout if p.returncode == 0 and len(p.stdout) <= 65536 else b""
    (dbpath,) = path.glob("state/**/history.sqlite")
    with database(dbpath) as db:
        head = db.execute(
            "select state from events order by seq desc limit 1"
        ).fetchone()[0]
    objects = dbpath.parent / "objects"
    version = saved(dbpath, head)["tree"]["solution.py"]
    code = (objects / version).read_bytes()
    if q.sha(code) != version:
        raise ValueError("corrupt local submission")
    return code if len(code) <= 65536 else b""


def trial(
    dest,
    binary,
    task,
    mode,
    limits,
    arm,
    *,
    edit_handles=False,
    close_turns=False,
    repo_tools=False,
):
    matrix.admission("http")
    dest.mkdir(parents=True)
    env = nullcontext(None)
    if mode == "pipe":
        env = q.gym.sandbox(task.image, task.base) if task.base else q.box()
    with env as execute:
        if execute and task.base:
            execute(STABLE_BASE)
        elif execute:
            execute("git init -q && touch solution.py && git add solution.py")
        start = time.monotonic()
        flags = ["--edit-handles"] if edit_handles else []
        if repo_tools:
            flags.append("--repo-tools")
        if close_turns:
            flags.append("--close-turns")
        status = invoke(
            dest, binary, task.prompt, limits, execute, arm == "fault", flags
        )
        wall = time.monotonic() - start
        try:
            code = extract(dest, execute, task.base is not None)
            collected = True
        except (ValueError, subprocess.SubprocessError) as e:
            if not task.base:
                raise
            print("patch unavailable", type(e).__name__, flush=True)
            code, collected = b"", False
    if (
        matrix.trials.GPU / "power_dpm_force_performance_level"
    ).read_text().strip() != "high":
        raise RuntimeError("lost clock setting")
    with urllib.request.urlopen(q.URL + "/health", timeout=5) as response:
        if not json.load(response)["loaded"]:
            raise RuntimeError("model not loaded")
    with urllib.request.urlopen(q.URL + "/v1/models", timeout=5) as response:
        engine = json.load(response)["data"][0]["meta"]["engine"]
    ref = q.load(Path("docs/harness/h14.json"))["manifest"]["model"]
    for k, v in ref.items():
        if isinstance(v, dict):
            if any(engine[k][field] != item for field, item in v.items()):
                raise ValueError("unexpected model settings")
        elif engine[k] != v:
            raise ValueError("unexpected server settings")
    if engine["kv_hot"] != KV_HOT:
        raise RuntimeError("unexpected GPU cache size")
    if engine["prefill_chunk_tokens"] != 1024:
        raise RuntimeError("unexpected chunk size")
    q.write(dest / "submission", code)
    q.write(
        dest / "record.json",
        {
            "key": task.key,
            "mode": mode,
            "arm": arm,
            "seed": SEED,
            "wall_s": wall,
            "clock": "high",
            "engine": q.digest(engine),
            "binary": q.checksum(binary),
            "status": status,
            "collected": collected,
        },
    )
    q.write(dest / "checksum.json", checkpoint(dest))
    print(task.key[:18], mode, arm, status, round(wall, 2), flush=True)


def checkpoint(dest):
    return {
        f: q.checksum(dest / f)
        for f in ("record.json", "submission", "pipe.json", "output")
    }
