"""Reconcile private task traces and bind each external grade to its submission."""

import json
import subprocess
from collections import Counter

import cohort_tasks as tasks
import cohort_trial as trial
import quality as q
from census_history import database
from h14_report import saved


def trace(
    dest,
    task,
    mode,
    arm,
    limits,
    *,
    edit_handles=False,
    close_turns=False,
    repo_tools=False,
):
    (path,) = dest.glob("state/**/history.sqlite")
    with database(path) as db:
        events = [
            (kind, json.loads(data), head)
            for kind, data, head in db.execute(
                "select kind,data,state from events where branch='main' order by seq"
            )
        ]
    raw = q.load(dest / "pipe.json")
    prompts, replies, checks, inputs, outputs = [], [], [], [], []
    names = Counter()
    failures = Counter()
    pending, request = None, None
    reused = injected = abandoned = 0
    closing = False
    for kind, data, head in events:
        if kind == "decision":
            raise ValueError("unexpected controller")
        if kind == "user" and data["instruction"] != task.prompt:
            raise ValueError("changed task")
        if kind == "request":
            if request is not None:
                raise ValueError("missing reply")
            if closing or data.get("closing", False) and not close_turns:
                raise ValueError("unexpected closing request")
            closing = data.get("closing", False)
            if close_turns:
                reserve = min(512, limits["call"], limits["generated"])
                remaining = limits["generated"] - sum(
                    r["completion_tokens"] for r in replies
                )
                limit = reserve if closing else min(limits["call"], remaining - reserve)
                if data["limit"] != limit or limit <= 0 or limit > remaining:
                    raise ValueError("invalid generation reserve")
            request = data["request_id"]
            prompts.append(data["prompt"])
        if kind == "reply":
            if request != data["request_id"]:
                raise ValueError("unmatched reply")
            request = None
            replies.append(data["usage"])
        if kind == "abandoned":
            if not close_turns or data["request_id"] != request:
                raise ValueError("unmatched abandoned request")
            request = None
            abandoned += 1
            if not closing:
                outputs.append(["abandoned"])
        if kind == "discard":
            if not close_turns or closing or request is not None:
                raise ValueError("unexpected discarded reply")
            outputs.append(["discard", data["reason"]])
        if closing and kind in ("tool_start", "tool_reuse", "check_start"):
            raise ValueError("tool during closing")
        if kind == "tool_start":
            if pending is not None:
                raise ValueError("overlapping tools")
            pending = data
            inputs.append([data["name"], data["input_hash"]])
        if kind == "tool_reuse":
            reused += 1
        if kind == "tool_end":
            if pending is None or pending["id"] != data["id"]:
                raise ValueError("unmatched tool")
            name = pending["name"]
            pending = None
            out = data["output"]
            names[name] += 1
            if mode == "pipe":
                n = names.total()
                call, code, text = raw[n - 1]
                if call["tool"] != name or out != {
                    "id": call["id"],
                    "exit": code,
                    "output": trial.visible(name, call["args"], text),
                }:
                    raise ValueError("pipe evidence mismatch")
                if arm == "fault" and n % 3 == 0:
                    if (code, text) != trial.FAILURE:
                        raise ValueError("missing injected failure")
                    injected += 1
            if "error" in out or out.get("exit", 0) != 0 or out.get("passed") is False:
                failures[name] += 1
        if kind in ("round", "turn"):
            msgs = saved(path, head)["messages"]
            message = next(m for m in reversed(msgs) if m["role"] == "assistant")
            outputs.append(
                [
                    message["content"],
                    [c["function"] for c in message.get("tool_calls", [])],
                ]
            )
        if kind in ("check_end", "tool_end"):
            check = data.get("output", data)
            if "scope" in check:
                if (
                    q.checksum(path.parent / "objects" / check["artifact"])
                    != check["artifact"]
                ):
                    raise ValueError("check artifact changed")
                checks.append(
                    [check[k] for k in ("snapshot", "exit", "passed", "valid")]
                )
    last, data, head = events[-1]
    result = saved(path, head)
    if result.get("edit_handles", False) is not edit_handles:
        raise ValueError("unexpected edit policy")
    if result.get("repo_tools", False) is not repo_tools:
        raise ValueError("unexpected repository tool policy")
    if result.get("close_turns", False) is not close_turns:
        raise ValueError("unexpected closing policy")
    if last == "turn" and closing != (data.get("status") in ("blocked", "budget")):
        raise ValueError("missing closing answer or request")
    c = result["counters"]
    generated = sum(u["completion_tokens"] for u in replies)
    fresh = sum(
        u["prompt_tokens"] - u["prompt_tokens_details"]["cached_tokens"]
        for u in replies
    )
    if (
        last not in ("turn", "interrupted")
        or result["task"] != task.prompt
        or pending is not None
        or len(raw) != (names.total() if mode == "pipe" else 0)
        or not replies
        or replies[0]["prompt_tokens_details"]["cached_tokens"] != 0
        or (last == "turn" and (request is not None or len(outputs) != len(prompts)))
        or generated > limits["generated"]
        or len(prompts) > limits["rounds"] + 1
        or (len(prompts), names.total(), reused, generated, fresh)
        != (c["calls"], c["tools"], c["reused"], c["generated"], c["prefill"])
    ):
        raise ValueError("inconsistent agent history")
    if (
        mode == "local"
        and trial.extract(dest, None, False) != (dest / "submission").read_bytes()
    ):
        raise ValueError("local submission changed")
    return {
        "complete": last == "turn",
        "stop": "answer" if last == "turn" else data["error"],
        "rounds": len(prompts),
        "missing_usage": abandoned + int(request is not None),
        "tools": names.total(),
        "failed": failures.total(),
        "injected": injected,
        "calls_by_tool": dict(names),
        "failures_by_tool": dict(failures),
        "reused": reused,
        "generated": generated,
        "fresh": fresh,
        "prompts": q.digest(prompts),
        "usage": q.digest(replies),
        "assistant": q.digest(outputs),
        "tree": q.digest(result["tree"]),
        "checks": q.digest(checks),
        "inputs": q.digest(inputs),
        "submission": q.checksum(dest / "submission"),
    }


def records(dest, spec, block, bank):
    guard = dest / "guard"
    build = (guard / "build").read_text().split()[0]
    if build != spec["sha256"]["server"] or (guard / "diagnostic.log").read_bytes():
        raise ValueError("guard or server mismatch")
    expected = {dest / "jobs" / key / mode / arm for key, mode, arm in block}
    if set(dest.glob("jobs/*/*/*")) != expected or len(expected) != len(block):
        raise ValueError("missing or duplicate trial")
    rows = {}
    engines = set()
    for key, mode, arm in block:
        path = dest / "jobs" / key / mode / arm
        cp = trial.checkpoint(path)
        saved_row = q.load(path / "record.json")
        engines.add(saved_row["engine"])
        if (
            cp != q.load(path / "checksum.json")
            or saved_row["clock"] != "high"
            or saved_row["binary"] != spec["sha256"][spec["bins"][arm]]
            or [saved_row[k] for k in ("key", "mode", "arm", "seed")]
            != [key, mode, arm, tasks.SEED]
        ):
            raise ValueError("changed trial")
        row = trace(
            path,
            bank[key],
            mode,
            arm,
            spec["limits"],
            edit_handles=spec["edit_handles"] and mode == "local" and arm == "after",
            close_turns=spec["close_turns"] and arm == "after",
            repo_tools=spec["repo_tools"] and mode == "local" and arm == "after",
        )
        if (saved_row["status"] == 0) != row["complete"]:
            raise ValueError("exit status mismatch")
        row.update(
            key=key,
            mode=mode,
            seed=tasks.SEED,
            group=bank[key].group,
            wall_s=saved_row["wall_s"],
            collected=saved_row["collected"],
        )
        rows[key, mode, arm] = (path, row, q.digest([cp, row]))
    if len(engines) != 1:
        raise ValueError("engine differed within block")
    return rows


def grade(dest, tier, rows, bank):
    target = dest / "grades.json"
    if target.exists():
        raise ValueError("already graded")
    if tier == "gym":
        tests = tasks.gym_rows(bank, grade=True)
    else:
        tests = {k: t for _, k, _, t, _ in tasks.public(tier)}
    results = []
    for (key, _, _), (path, row, digest) in rows.items():
        code = (path / "submission").read_bytes()
        if q.sha(code) != row["submission"]:
            raise ValueError("changed submission")
        if not row["collected"]:
            verdict = {"valid": False, "resolved": False, "reason": "collection"}
        elif tier == "gym":
            try:
                verdict = q.gym.grade(tests[key], bank[key].image, code)
            except subprocess.SubprocessError as e:
                verdict = {
                    "valid": False,
                    "resolved": False,
                    "reason": type(e).__name__,
                }
        else:
            verdict = {"valid": True, "resolved": q.grade(code, tests[key])}
        results.append({"trial": digest, "verdict": verdict})
    q.write(target, results)


def graded(dest, rows):
    grades = q.load(dest / "grades.json")
    result = {}
    for (key, (_, row, digest)), entry in zip(rows.items(), grades, strict=True):
        if entry["trial"] != digest:
            raise ValueError("unverified grade")
        grade = entry["verdict"]
        result[key] = dict(row, valid=grade["valid"], resolved=grade["resolved"])
    return result
