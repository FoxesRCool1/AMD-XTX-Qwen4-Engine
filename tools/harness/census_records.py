"""Read the documented H13 sources. Never discover pilot jobs by scanning directories."""

import hashlib
import json
import re

from census_history import Run, ending, history, outcome


def load(path):
    return json.loads(path.read_bytes())


def locked(root, seal):
    plan = load(root / "plan.json")
    data = json.dumps(plan, sort_keys=True, allow_nan=False).encode()
    if hashlib.sha256(data).hexdigest() != load(root / seal):
        raise ValueError("plan digest mismatch")
    return plan


def batch_bounds(failures, minimum, maximum, capacity):
    """Extrema over consecutive nonempty batches consistent with the saved order."""
    n = len(failures)
    if not n and not minimum:
        return (0, 0)
    # For each possible prefix length keep only the best and worst totals.
    # The next batch depends solely on the position of this boundary.
    prior = {0: (0, 0)}
    possible = []
    for count in range(1, maximum + 1):
        current = {}
        limit = n - max(0, minimum - count)
        for start, (low, high) in prior.items():
            bad = 0
            for end in range(start + 1, min(limit, start + capacity) + 1):
                bad |= failures[end - 1]
                a, b = current.get(end, (n + 1, -1))
                current[end] = min(a, low + bad), max(b, high + bad)
        if count >= minimum and n in current:
            possible.append(current[n])
        prior = current
    if not possible:
        raise ValueError("inconsistent tool rounds")
    return min(a for a, _ in possible), max(b for _, b in possible)


def flat(job, grade, limits=None):
    # The original H04 adapter recorded the process status and (name, exit) pairs.
    stop = job.get("stop")
    if stop is None:
        stop = "complete" if job["exit"] == 0 else "incomplete"
    result = Run(grade=grade)
    reason = ending(stop)
    if stop == "truncated_or_empty" and limits:
        if job.get("generated") == limits["generated"]:
            reason = "truncated_at_token_limit"
        elif job.get("calls") and job["calls"][-1].get("predicted_n") == limits["call"]:
            reason = "truncated_at_call_limit"
    result.ends[reason] += 1
    counts = job.get("counters") or {}
    tools = job["tools"]
    if type(tools) is int:
        # H12 remote records have totals only. Neither failures nor successes
        # can be inferred from the verdict on the returned file.
        if tools < 0:
            raise ValueError("negative tool count")
        result.unobserved = tools
        return result
    failures = []
    for tool in tools:
        if isinstance(tool, list):
            name, code = tool
        else:
            name, code = tool["name"], tool["exit"]
        label = outcome({"exit": code})
        result.add(name, label)
        failures.append(label != "ok")
    if result.executed != counts.get("tools", len(tools)):
        raise ValueError("pipe counter mismatch")
    if counts.get("reused"):
        result.add("unspecified", "reused", counts["reused"])
    # Archived flat lists lack boundaries. All model responses except the
    # last must have executed or reused at least one tool to reach the next.
    python = isinstance(job.get("calls"), list)
    calls = len(job["calls"]) if python else counts.get("calls")
    if calls is None:
        result.rounds = (int(result.failed > 0), result.failed)
    else:
        # A timeout or bad argument can cut the final batch short. A token
        # limit is checked before requesting the next response.
        maximum = (
            calls
            if stop in {"timeout", "invalid_call", "token_limit", "incomplete"}
            else max(0, calls - 1)
        )
        minimum = calls if stop == "token_limit" else max(0, calls - 1)
        # Reused calls have no position in a flat log. Each can occupy
        # at most one round with no recorded tool execution.
        minimum = max(0, minimum - counts.get("reused", 0))
        result.rounds = batch_bounds(failures, minimum, maximum, 16 if python else len(tools))
    return result


def graded_job(path, entry=None, limits=None):
    data = load(path / "execution.json")
    if entry and (data["run_id"], data["action"], data["seed"]) != (
        entry["run"],
        entry["arm"],
        entry["seed"],
    ):
        raise ValueError("execution identity mismatch")
    after = path / "after.json"
    grade = None
    if after.exists():
        record = load(after)
        if entry and record["run_id"] != entry["run"]:
            raise ValueError("grade identity mismatch")
        if record["valid"] is True:
            grade = record["resolved"]
            if type(grade) is not bool:
                raise ValueError("nonbinary grade")
    return flat(data, grade, limits)


def training(root):
    plan = locked(root, "lock.json")
    if plan["suite"] != "swe-gym-lite":
        raise ValueError("unexpected pilot suite")
    train = {t["id"] for t in plan["tasks"] if t["split"] == "train"}
    seen = set()
    for entry in plan["jobs"]:
        if entry["id"] not in train:
            continue
        arm, run = entry["arm"], entry["run"]
        if (
            arm not in {"off", "low", "high"}
            or not re.fullmatch("[0-9a-f]{32}", run)
            or run in seen
        ):
            raise ValueError("invalid training job")
        seen.add(run)
        path = root / "jobs" / run
        if not (path / "execution.json").exists():
            if path.exists():
                raise ValueError("partial training job")
            yield arm, Run(unstarted=True)
        else:
            yield arm, graded_job(path, entry, plan["cfg"]["limits"])


def checkpoint(path):
    hashes = {
        name: hashlib.sha256((path / name).read_bytes()).hexdigest()
        for name in ("solution.py", "record.json")
    }
    if hashes != load(path / "checkpoint.json"):
        raise ValueError("changed submission")
    return hashes


def quality(root):
    plan = locked(root, "controls.json")
    pairs = load(root / "pairs.json")
    found = set()
    for (suite, key, arms, _), pair in zip(plan["tasks"], pairs, strict=True):
        if (suite, key) != (pair["suite"], pair["key"]) or set(arms) != {"python", "rust"}:
            raise ValueError("unmatched public pair")
        for arm in arms:
            path = root / "jobs" / key / arm
            checkpoint(path)
            if path in found or type(pair[arm]["passed"]) is not bool:
                raise ValueError("invalid public job")
            found.add(path)
            yield (
                "public/" + arm,
                flat(load(path / "record.json"), pair[arm]["passed"], plan["limits"]),
            )
    if found != {p.parent for p in root.glob("jobs/*/*/record.json")}:
        raise ValueError("unexpected public job")


def matrix(root, version):
    plan = locked(root, "controls.json")
    grades = load(root / "grades.json")
    order = [(mode, *job) for mode in ("http", "native") for job in plan["order"][mode]]
    found = set()
    for (mode, budget, key, arm), grade in zip(order, grades, strict=True):
        path = root / mode / budget / key / arm
        hashes = checkpoint(path)
        if grade != {**hashes, "passed": grade["passed"]} or type(grade["passed"]) is not bool:
            raise ValueError("H12 grade mismatch")
        data = load(path / "record.json")
        if (data["budget"], data["key"], data["arm"]) != (budget, key, arm) or path in found:
            raise ValueError("H12 identity mismatch")
        found.add(path)
        if arm in {"C", "D", "E", "F"}:
            (db,) = (path / "state").rglob("history.sqlite")
            run = history(db)
            run.grade = grade["passed"]
            if run.executed != data["tools"] or run.ends.total() != 1:
                raise ValueError("H12 counter mismatch")
            reason = next(iter(run.ends))
            stop = (
                "complete"
                if reason == "answer"
                else "rejected"
                if reason.startswith("rejected:")
                else "interrupted"
            )
            if stop != data["stop"]:
                raise ValueError("H12 stop mismatch")
        elif arm in {"A", "B", "C-pipe"}:
            run = flat(data, grade["passed"])
        else:
            raise ValueError("unexpected H12 arm")
        yield f"h12/{version}/{budget}/{arm}", run
    if found != {p.parent for p in root.glob("*/*/*/*/record.json")}:
        raise ValueError("unexpected H12 job")


def local_arm(group, name):
    # Keep builds that exercised the same mechanism together. Restrict
    # labels to known experiment names, never arbitrary workspace paths.
    if group == "harness-ref":
        if re.fullmatch(r"(http|native)-demo[2-4]?", name):
            return "ref/" + name.rstrip("234")
        if re.fullmatch(r"(again|budget|roles|final)-swarm2?", name):
            return "ref/" + name.split("-")[1]
        if name in {"roles-run", "http-long", "native-long", "shadow", "vision", "vision3"}:
            return "ref/" + name.rstrip("3")
    elif group == "h10":
        if re.fullmatch(r"(before|after|checked|review|final)-(run|swarm2?)", name):
            return "h10/" + name.split("-")[1]
        if name in {"feature", "feature-run", "feature-swarm", "feature-swarm2", "evict"}:
            return "h10/" + name
    elif group == "h11":
        if re.fullmatch(
            r"(final/)?(disabled|context|replace|prefill|overlap|shadow|combined|ref)", name
        ):
            return "h11/" + name.split("/")[-1]
    elif group == "h12" and name in {"demo-http", "demo-native", "stopped-before-request"}:
        return "h12/" + name
    raise ValueError("unrecognized development history")


def records(base):
    decision = base / "runs/decision"
    for folder, label in (("pilot", "pilot"), ("harness-seed47", "seed47")):
        for arm, run in training(decision / folder):
            yield label + "/" + arm, run
    tasks = {
        t["hash"] for t in locked(decision / "pilot", "lock.json")["tasks"] if t["split"] == "train"
    }
    target = base / "target"
    for group in ("harness-ref", "agent-prio2", "h10", "h11", "h12"):
        root = target / group
        if not root.is_dir():
            raise ValueError("missing development source")
        for f in sorted(root.glob("*/execution.json")):
            name = f.parent.name
            if group == "agent-prio2" and name in {"http", "native", "http2", "native2"}:
                label = "prio2/" + name.rstrip("2")
            elif group in {"harness-ref", "h11"} and name in {
                "dev",
                "dev-c",
                "dev-d",
                "dev-fixed",
                "dev-shadow",
            }:
                label = ("ref/" if group == "harness-ref" else "h11/") + name
            else:
                raise ValueError("unknown development job")
            if load(f.parent / "freeze.json")["task"] not in tasks:
                raise ValueError("development task outside training selection")
            yield label, graded_job(f.parent)
        # Match only agent state trees. Matrix histories are joined below
        # to their checkpoint records, never counted twice.
        for pattern in ("*/state", "final/*/state"):
            for state in sorted(root.glob(pattern)):
                label = local_arm(group, state.parent.relative_to(root).as_posix())
                for db in sorted(state.rglob("history.sqlite")):
                    yield label, history(db)
    yield from quality(target / "quality-prio6/completed")
    yield from matrix(target / "h12/matrix", "original")
    yield from matrix(target / "h12/fixed/matrix", "fixed")
