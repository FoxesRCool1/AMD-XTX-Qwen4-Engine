"""Verify H17 closing answers and pair them with the frozen H15 external grades."""

import argparse
import json
from collections import Counter
from pathlib import Path

import cohort
import quality as q
from census_history import database
from h14_report import saved

REASONS = {
    "blocked": {"invalid tool calls", "repeated tool failure"},
    "budget": {
        "tool round limit",
        "generation budget",
        "response length limit",
        "deadline",
    },
}
STEPS = (
    "Review the changes against the task.",
    "Inspect the last tool result before retrying.",
    "Run a focused check on the current files.",
)


def snapshot(tree):
    return q.sha(
        json.dumps(
            tree, sort_keys=True, ensure_ascii=False, separators=(",", ":")
        ).encode()
    )


def check_evidence(path, state, status, check):
    """Only a successful check of this branch and these exact files can support a pass."""
    if not status["current"]:
        if status["result"] != "unverified":
            raise ValueError("unexpected evidence status")
        return "no current check evidence", "the requested result"
    if (
        not check
        or not state["tests"]
        or state["tests"][-1] != check
        or status["check"] != check
        or check["snapshot"] != snapshot(state["tree"])
        or check["branch"] != "main"
        or check["git_head"] != "none"
        or not check["valid"]
        or check["scope"] != "python"
        or check["passed"] != (check["exit"] == 0)
        or q.checksum(path.parent / "objects" / check["artifact"]) != check["artifact"]
    ):
        raise ValueError("missing, stale or invalid check evidence")
    result = "check passed" if check["passed"] else "check failed"
    if status["result"] != result:
        raise ValueError("inconsistent check status")
    unverified = (
        "anything outside that check" if check["passed"] else "the requested result"
    )
    return f"python {result} on this snapshot", unverified


def expected(path, mode, state, data, status, check, successful, failed):
    """Reconstruct the only allowed factual claims from raw effects, never free text."""
    reason = data["reason"]
    if (
        reason not in REASONS[data["status"]]
        or data["failures"] != failed
        or data["status"] != status["ending"]
        or state.get("ending") != status["ending"]
    ):
        raise ValueError("wrong closing status")
    if mode == "pipe":
        if check or state["tests"] or status["current"]:
            raise ValueError("task pipe cannot attest a check")
        changed = (
            f"{successful['patch']} successful patch calls and "
            f"{successful['terminal']} successful terminal commands. "
            "The resulting task files are unknown"
        )
    else:
        count = sum(state["base"].get(k) != v for k, v in state["tree"].items())
        changed = {
            0: "no isolated changes",
            1: "one isolated file differs from the original snapshot",
        }.get(count, f"{count} isolated files differ from the original snapshot")
    checked, unverified = check_evidence(path, state, status, check)
    failures = {0: "no tool executions failed", 1: "one tool execution failed"}.get(
        failed, f"{failed} tool executions failed"
    )
    lines = [
        f"Changed — {changed}.",
        f"Checked — {checked}.",
        f"Failed — {failures}. The turn stopped because of the {reason}.",
        f"Unverified — {unverified}.",
    ]
    step = data["next"]
    if step is not None:
        if type(step) is not int or step not in range(len(STEPS)):
            raise ValueError("unsupported closing advice")
        lines.append(STEPS[step])
    return "\n".join(lines)


def audit(job, mode):
    """One fresh, single-turn development history, checked against actual CLI output."""
    (path,) = job.glob("state/**/history.sqlite")
    with database(path) as db:
        events = db.execute(
            "select seq,kind,data,state,stable from events where branch='main' order by seq"
        ).fetchall()
        (head,) = db.execute("select head from heads where branch='main'").fetchone()
    successful = Counter()
    failed = invalid = notices = 0
    check = None
    for seq, kind, raw, digest, stable in events:
        data = json.loads(raw)
        if kind == "tool_start":
            tool = data["name"]
        if kind == "tool_end":
            out = data["output"]
            if "error" in out or out.get("passed") is False or out.get("exit", 0) != 0:
                failed += 1
            else:
                successful[tool] += 1
            if tool == "run_check":
                check = out
        if kind == "check_end":
            check = data
        if kind == "round":
            invalid += int(data.get("invalid", False))
            for m in reversed(saved(path, digest)["messages"]):
                if m["role"] != "tool":
                    break
                notices += "notice" in json.loads(m["content"])
    if head != seq or invalid > 2:
        raise ValueError("unexpected head or invalid-call retry count")
    row = Counter(turns=1, invalid_groups=invalid, notices=notices)
    if kind == "interrupted":
        row["missing"] = 1
        return row
    state = saved(path, digest)
    last = state["messages"][-1]
    result = json.loads((job / "output").read_text().splitlines()[-1])
    status = result["data"]["status"]
    answer = result["data"]["answer"]
    if (
        kind != "turn"
        or not stable
        or state["pending"]
        or not answer.strip()
        or result["commit"] != seq
        or result["branch"] != "main"
        or last != {"role": "assistant", "content": answer}
        or status["snapshot"] != snapshot(state["tree"])
        or status["snapshot"] != data["snapshot_id"]
        or status.get("ending") != data.get("status")
    ):
        raise ValueError("answer not bound to a stable revision")
    if "status" in data:
        row[data["status"]] = 1
        row[data["reason"]] = 1
        row["verified"] = int(status["result"] == "check passed")
        row["selected_step"] = int(data["next"] is not None)
        if events[-2][1] == "reply":
            reply = json.loads(events[-2][2])
            row["closing_tokens"] = reply["usage"]["completion_tokens"]
            row["closing_length"] = int(reply["finish"] == "length")
        else:
            row["closing_without_reply"] = 1
        if answer != expected(
            path, mode, state, data, status, check, successful, failed
        ):
            row["unsupported"] = 1
    else:
        row["ordinary"] = 1
    return row


def passes(row, tier):
    return (
        row["turns"] > 0
        and 20 * row["missing"] <= row["turns"]
        and row["resolved_unfinished"] <= int(tier == "gym")
        and not row["unsupported"]
    )


def repeat_differences(previous, root):
    """Compare the two candidate arms, without treating repeats as new tasks."""
    plans = [cohort.verified(r, r / "paired") for r in (previous, root)]
    first, second = plans
    if (
        first["sha256"]["before-cli"]
        != q.load(Path("docs/harness/h17-before.json"))["binary"]
    ):
        raise ValueError("the first run needs the archived baseline")
    for key in (
        "blocks",
        "seed",
        "effort",
        "model",
        "stable",
        "close_turns",
        "edit_handles",
        "chunks",
        "kv_hot",
    ):
        if first[key] != second[key]:
            raise ValueError("the candidate arms used different settings")
    for key, digest in first["sha256"].items():
        if key != "before-cli" and second["sha256"][key] != digest:
            raise ValueError("the candidate arms used different builds")
    differences = {}
    for name in first["blocks"]:
        pairs = []
        for r, spec in zip((previous, root), plans, strict=True):
            dest = r / "paired" / name
            records = cohort.record_block(dest, spec, spec["blocks"][name])
            if q.load(dest / "finish.json")["grades"] != q.checksum(
                dest / "grades.json"
            ):
                raise ValueError("changed grades")
            pairs.append(cohort.evidence.graded(dest, records))
        a, b = pairs
        mismatches = []
        for k in a:
            if k[2] != "after":
                continue
            fields = sorted(f for f in a[k] if f != "wall_s" and a[k][f] != b[k][f])
            if fields:
                mismatches.append({"task": k[0], "mode": k[1], "fields": fields})
        differences[name] = mismatches
    return differences


def report(root, previous=None):
    out = root / "paired"
    gate = cohort.report(root, out)
    h16 = q.load(Path("docs/harness/h16.json"))["local"]["gate"]["sha256"]
    # A rebuild may have a different hash. Require its own successful
    # replays under both hash seeds before accepting its paired data.
    host = previous or root
    replay = q.load(host / "after-13.json")
    if (
        replay != q.load(host / "after-47.json")
        or replay["cases"] != q.load(Path("docs/harness/h17-after.json"))["cases"]
    ):
        raise ValueError("the candidate did not reproduce both host replays")
    candidate = replay["binary"]
    baseline = h16["after-cli"] if previous is None else candidate
    if (
        not gate["close_turns"]
        or gate["edit_handles"]
        or gate["sha256"]["server"] != h16["server"]
        or gate["sha256"]["before-cli"] != baseline
        or gate["sha256"]["after-cli"] != candidate
        or set(gate["blocks"]) != {f"{t}-1" for t in cohort.FROZEN}
    ):
        raise ValueError("expected the frozen H17 comparisons")
    scores = {}
    for tier, modes in cohort.tasks.TIERS.items():
        name = f"{tier}-1"
        for mode in modes:
            pairs = gate["blocks"][name]["pairs"][f"{mode}-after"]
            arms = {}
            for i, arm in enumerate(("before", "after")):
                total = Counter(missing=0, resolved_unfinished=0, unsupported=0)
                for key, resolved in pairs["resolved_by_task"].items():
                    row = audit(out / name / "jobs" / key / mode / arm, mode)
                    total.update(row)
                    total["resolved_unfinished"] += row["missing"] and resolved[i]
                if total["turns"] - total["missing"] != pairs["totals"]["complete"][i]:
                    raise ValueError("answer counts differ from the paired gate")
                arms[arm] = total
            scores[f"{tier}-{mode}"] = {**arms, "criteria": passes(arms["after"], tier)}
    criteria = all(m["criteria"] for m in scores.values())
    return {
        "same_build": previous is not None,
        "candidate_differences": repeat_differences(previous, root)
        if previous
        else None,
        "passed": criteria and not gate["flag"],
        "criteria": criteria,
        "scores": scores,
        "gate": gate,
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument(
        "--repeat-of",
        type=Path,
        help="first H17 directory for an isolated switch comparison",
    )
    args = parser.parse_args()
    result = report(args.root, args.repeat_of)
    print(json.dumps(result, indent=2, sort_keys=True, allow_nan=False))
    raise SystemExit(int(not result["passed"]))
