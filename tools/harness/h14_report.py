"""Verify H14's ordered trajectories and grade only the completed experiment."""

import argparse
import json
from collections import Counter, defaultdict
from pathlib import Path

import h14
import quality as q
from census_history import database, ending


def saved(path, digest):
    obj = path.parent / "objects" / digest
    if q.checksum(obj) != digest:
        raise ValueError("state hash mismatch")
    return q.load(obj)


def trace(path):
    row = q.load(path / "record.json")
    (dbpath,) = (path / "state").rglob("history.sqlite")
    with database(dbpath) as db:
        events = [
            (kind, json.loads(data), state)
            for kind, data, state in db.execute(
                "select kind,data,state from events where branch='main' order by seq"
            )
        ]
    prompts, usage, checks, actions = [], [], [], []
    audit = []
    outstanding = None
    for kind, data, head in events:
        if kind == "request":
            if outstanding is not None:
                raise ValueError("missing intermediate reply")
            outstanding = data["request_id"]
            prompts.append(data["prompt"])
        elif kind == "reply":
            if outstanding != data["request_id"]:
                raise ValueError("unmatched response")
            outstanding = None
            usage.append(data["usage"])
        elif kind in ("tool_end", "check_end"):
            check = data.get("output", data)
            if "run" in check:
                audit.append(check)
            if "passed" in check and "scope" in check:
                if not all(k in check for k in ("duration_ms", "finished", "artifact")):
                    raise ValueError("lost raw timing evidence")
                digest = check["artifact"]
                if q.checksum(dbpath.parent / "objects" / digest) != digest:
                    raise ValueError("changed check artifact")
                checks.append([check[k] for k in ("snapshot", "valid", "passed", "exit")])
        elif kind in ("round", "turn"):
            # Compare assistant text and ordered function names/arguments without
            # server-generated IDs. The actual input comparison uses stored token hashes.
            messages = saved(dbpath, head)["messages"]
            reply = next(m for m in reversed(messages) if m["role"] == "assistant")
            actions.append([reply["content"], [c["function"] for c in reply.get("tool_calls", [])]])
            if row["arm"] == "stable" and kind == "round":
                for m in reversed(messages):
                    if m["role"] != "tool":
                        break
                    if m["name"] == "run_check":
                        view = json.loads(m["content"])
                        if {"finished", "duration_ms", "artifact", "run", "source"} & view.keys():
                            raise ValueError("unstable check metadata")
    last, data, head = events[-1]
    result = saved(dbpath, head)
    if result["tests"] != audit or result["counters"]["checks"] != len(audit):
        raise ValueError("check evidence differs from the event log")
    if not usage or usage[0]["prompt_tokens_details"]["cached_tokens"] != 0:
        raise ValueError("missing generation or nonempty initial cache")
    if (
        result["counters"]["calls"] != len(prompts)
        or result["counters"]["generated"] != row["generated"]
        or row["generated"] != sum(u["completion_tokens"] for u in usage)
    ):
        raise ValueError("inconsistent usage")
    if row["key"] == "demo":
        info = q.load(path / "result.json")
        if (
            last != "turn"
            or not info["checked"]
            or not info["original_unchanged"]
            or info["prompts"] != prompts
            or info["counters"] != result["counters"]
        ):
            raise ValueError("incomplete demo")
        submission = info["diff"]
    else:
        submission = q.checksum(path / "solution.py")
        if (
            result["tree"]["solution.py"] != submission
            or (path / "project/solution.py").read_bytes()
        ):
            raise ValueError("changed submission")
    stop = row["stop"]
    if stop == "interrupted":
        stop = ending(data["error"])
    if (stop == "complete") != (last == "turn") and stop != "timeout":
        raise ValueError("inconsistent turn ending")
    if stop == "complete" and (outstanding is not None or len(actions) != len(prompts)):
        raise ValueError("incomplete response accounting")
    return {
        "mode": row["mode"],
        "prompts": prompts,
        "generated": row["generated"],
        "usage": q.digest(usage),
        "missing_usage": int(outstanding is not None),
        "assistant": q.digest(actions),
        "file": submission,
        "tree": q.digest(result["tree"]),
        "check_results": q.digest(checks),
        "checks": [
            {k: item[k] for k in ("artifact", "duration_ms", "finished", "valid", "passed")}
            for item in audit
            if "scope" in item
        ],
        "stop": stop,
    }


def guard(root, block, plan, suffix=""):
    path = root / ("guard-" + block["name"] + suffix)
    kind = block["mode"]
    key = "server" if kind == "http" else "after-cli"
    binary = (path / "build").read_text().split()[0]
    if (path / "diagnostic.log").read_bytes() or binary != plan["sha256"][key]:
        raise ValueError("guard failed or wrong binary")
    if kind == "http":
        engine = q.load(path / "models")["data"][0]["meta"]["engine"]
        for field, value in plan["model"].items():
            if field == "ngram":
                if any(engine[field][k] != v for k, v in value.items()):
                    raise ValueError("changed weights")
            elif engine[field] != value:
                raise ValueError("changed configuration")


def checkpoint(root, runs, count):
    return {
        "completed": count,
        "sha256": q.digest(
            [
                [str(p.relative_to(root)), q.checksum(p / "record.json"), r]
                for p, r in list(runs.items())[:count]
            ]
        ),
    }


def verified(root, count=60):
    plan = h14.plan(root)
    if q.load(root / "plan.json") != plan:
        raise ValueError("changed H14 plan")
    runs = {}
    for block in plan["blocks"]:
        if len(runs) == count:
            break
        guard(root, block, plan)
        for key, arm in block["jobs"]:
            if len(runs) == count:
                break
            dest = root / block["name"] / key / arm
            row = q.load(dest / "record.json")
            if (row["arm"], row["key"], row["mode"], row["clock"], row["binary"]) != (
                arm,
                key,
                block["mode"],
                "high",
                plan["sha256"][h14.BINS[arm]],
            ):
                raise ValueError("wrong trial")
            runs[dest] = trace(dest)
    if len(runs) != count or set(runs) != {p for p in root.glob("*/*/*") if p.is_dir()}:
        raise ValueError("missing or duplicate trial")
    if count == 60:
        expected = {root / ("guard-" + b["name"]) for b in plan["blocks"]}
        if (root / "resume.json").exists():
            prior = q.load(root / "resume.json")
            n = prior["completed"]
            if not 0 < n < count or prior != checkpoint(root, runs, n):
                raise ValueError("changed pre-interruption trials")
            block = plan["blocks"][n // 10]
            expected.add(root / ("guard-" + block["name"] + "-resume"))
            guard(root, block, plan, "-resume")
        if set(root.glob("guard-*")) != expected:
            raise ValueError("unaccounted guard")
    return plan, runs


def grade(root, runs):
    output = root / "grades.json"
    if output.exists():
        raise ValueError("already graded")
    tests = {}
    for _, key, _, check, gold in h14.matrix.cohort():
        if not q.grade(gold.encode(), check) or q.grade(b"", check):
            raise ValueError("invalid controls")
        tests[key] = check
    results = []
    for path, run in runs.items():
        key = path.parent.name
        if key == "demo":
            continue
        code = (path / "solution.py").read_bytes()
        if q.sha(code) != run["file"]:
            raise ValueError("submission changed")
        passed = q.grade(code, tests[key])
        results.append(
            {"trace": q.digest(run), "record": q.checksum(path / "record.json"), "passed": passed}
        )
    q.write(output, results)


def common_prefix(prompts):
    prefix = 0
    for step in zip(*prompts, strict=False):
        if len(set(step)) != 1:
            break
        prefix += 1
    return prefix


def compare(runs):
    eligible = [r for r in runs if r["stop"] != "timeout"]
    prompts = [r["prompts"] for r in eligible]
    prefix = common_prefix(prompts)
    counts = Counter(r["mode"] for r in eligible)
    variants = len({tuple(p) for p in prompts})
    complete = Counter(r["mode"] for r in runs) == {"http": 3, "native": 3}
    sufficient = complete and prefix > 0 and min(counts["http"], counts["native"]) >= 2
    status = "failed" if variants > 1 else "passed" if sufficient else "inconclusive"
    return {
        "runs": len(runs),
        "time_excluded": len(runs) - len(eligible),
        "eligible": counts,
        "status": status,
        "unique_prompts": variants,
        "common_prefix": prefix,
        "rounds": [len(p) for p in prompts],
        "generated": [r["generated"] for r in eligible],
        "unique": {
            k: len({r[k] for r in eligible})
            for k in ("assistant", "usage", "file", "tree", "check_results")
        },
        "missing_usage": sum(r["missing_usage"] for r in eligible),
        "stops": Counter(r["stop"] for r in runs),
        "prompt_digests": sorted({q.digest(p) for p in prompts}),
    }


def report(root, plan, runs):
    grades = iter(q.load(root / "grades.json"))
    groups = defaultdict(list)
    passed = Counter()
    for path, run in runs.items():
        key, arm = path.parent.name, path.name
        if key != "demo":
            result = next(grades)
            if (
                type(result["passed"]) is not bool
                or result["trace"] != q.digest(run)
                or result["record"] != q.checksum(path / "record.json")
            ):
                raise ValueError("unverified grade")
            passed[arm, key] += result["passed"]
        groups[arm, key].append(run)
    if next(grades, None) is not None:
        raise ValueError("extra grades")
    names = {"demo": "demo"}
    seen = Counter()
    for suite, key, *_ in h14.matrix.cohort():
        seen[suite] += 1
        names[key] = f"{suite}-{seen[suite]}"
    arms = {}
    evidence = {}
    for arm in h14.BINS:
        cases = {}
        for key, name in names.items():
            summary = compare(groups[arm, key])
            if key != "demo":
                summary["passed_files"] = passed[arm, key]
            cases[name] = summary
        arms[arm] = cases
        checks = [c for key in names for r in groups[arm, key] for c in r["checks"]]
        evidence[arm] = {
            "checks": len(checks),
            "valid": sum(c["valid"] for c in checks),
            "passed": sum(c["passed"] for c in checks),
            "distinct": {
                k: len({c[k] for c in checks}) for k in ("artifact", "duration_ms", "finished")
            },
        }
    shared = {
        name: common_prefix([r["prompts"] for arm in h14.BINS for r in groups[arm, key]])
        for key, name in names.items()
    }
    if not all(shared.values()):
        raise ValueError("unpaired initial prompt")
    return {
        "scope": "public development only",
        "plan_sha256": q.digest(plan),
        "grades_sha256": q.checksum(root / "grades.json"),
        "trials": len(runs),
        "manifest": {k: plan[k] for k in ("sha256", "limits", "model", "seed", "datasets")},
        "grade_image": q.IMAGE,
        "clean_gpu_logs": len(plan["blocks"]) + int((root / "resume.json").exists()),
        "resume": q.load(root / "resume.json") if (root / "resume.json").exists() else None,
        "evidence": evidence,
        "common_prefix_both_arms": shared,
        "arms": arms,
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("--grade", action="store_true")
    args = parser.parse_args()
    spec, records = verified(args.root)
    if args.grade:
        grade(args.root, records)
    print(json.dumps(report(args.root, spec, records), indent=2, sort_keys=True, allow_nan=False))
