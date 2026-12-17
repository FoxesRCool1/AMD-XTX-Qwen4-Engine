"""Real 35B tool use. Verify the isolated snapshot bytes independently of the answer."""

import hashlib
import os
import subprocess
import time
from pathlib import Path

from h00_29_measure import BUILDS, CLIS, ROOT, emit, events, verify
from h00_29_tasks import EDITS, NAMES, digest
from h00_lab import Lab
from session_state import database, saved


def trial(arm, slot, lab):
    old, change, answer = EDITS[slot]
    before = old + "\n"
    expected = old.split("return ")[0] + "return " + answer + "\n"
    task = f"Read app.py with read_range and use apply_patch to edit its single return expression. Requirement: {change}. Replace only the expression, exactly with {answer!r}. Keep the final newline. Do not run checks. Reply only Edited."
    path = lab.project / "app.py"
    path.write_text(before)
    cmd = [
        CLIS[arm],
        "agent",
        "run",
        "--port",
        "18971",
        "--json",
        "--mode",
        "isolated-edit",
        "--effort",
        "off",
        "--seed",
        "11",
        "--per-call",
        "256",
        "--rounds",
        "5",
        "--seconds",
        "30",
        "--stable-tool-results",
        "--reference",
        task,
    ]
    start = time.monotonic_ns()
    run = subprocess.run(
        cmd, cwd=lab.project, env=lab.env, capture_output=True, timeout=45, check=False
    )
    ms = (time.monotonic_ns() - start) / 1e6
    (history,) = lab.sessions.rglob("history.sqlite")
    with database(history) as db:
        head = db.execute(
            "select state from events order by seq desc limit 1"
        ).fetchone()[0]
    state = saved(history, head)
    if path.read_text() != before or list(lab.project.iterdir()) != [path]:
        raise RuntimeError("live project changed")
    result = state["tree"].get("app.py")
    if (
        result
        and hashlib.sha256(
            (history.parent / "objects" / result).read_bytes()
        ).hexdigest()
        != result
    ):
        raise RuntimeError("damaged object")
    rows = events(lab)
    tools = [v["name"] for k, v in rows if k == "tool_start"]
    outputs = [v["output"] for k, v in rows if k == "tool_end"]
    valid = (
        not run.returncode
        and state["tree"] == {"app.py": digest(expected)}
        and tools == ["read_range", "apply_patch"]
        and len(outputs) == 2
        and outputs[-1].get("version") == result
    )
    emit(
        case="patch-" + NAMES[slot],
        arm=arm,
        profile="35B tools",
        build=BUILDS[arm],
        seed=11,
        task=digest(task),
        expected=digest(expected),
        result=result,
        tools=tools,
        wall_ms=ms,
        extra=max(0, len(tools) - 2),
        errors=sum("error" in v for v in outputs),
        prompts=[v["prompt"] for k, v in rows if k == "request"],
        status="PASS" if valid else "FAIL",
        reason="" if valid else "snapshot or tool sequence",
    )


if __name__ == "__main__":
    verify()
    if Path(os.environ["DECISION_SERVER"]).absolute() != ROOT / "server":
        raise RuntimeError("expected guarded worker")
    for slot in range(len(EDITS)):
        for arm in "ABC" if slot % 2 == 0 else "CBA":
            with Lab() as lab:
                trial(arm, slot, lab)
