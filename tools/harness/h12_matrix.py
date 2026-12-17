"""Freeze, execute and independently grade the public H12 development matrix."""

import argparse
import json
import os
import re
import subprocess
import urllib.request
from pathlib import Path

import h12_trials as trials
import quality as q

LIMITS = {
    "time": dict(q.LIMITS, seconds=30, generated=32768, call=4096, rounds=32),
    "tokens": dict(q.LIMITS, seconds=180, generated=4096, call=4096, rounds=32),
}
ARMS = {"http": ["A", "B", "C-pipe", "C"], "native": ["D", "E", "F"]}
COHORT = Path("target/quality-prio6")
GUARD = Path("tools/decision/xtx.sh")


def cohort():
    # Reuse the published hash order. No selection by solution or result.
    rows = list(q.cases(COHORT))
    for i in (0, 10, 1, 11):
        suite, key, _, prompt, tests, gold = rows[i]
        yield (
            suite,
            key,
            (
                "Also create test_solution.py with unittest coverage and run it using unittest discovery. "
                "Use only these two files.\n" + prompt
            ),
            tests,
            gold,
        )


def jobs(mode, cases):
    for j, budget in enumerate(LIMITS):
        for i, (_, key, prompt, _, _) in enumerate(cases):
            for arm in ARMS[mode][:: -1 if (i + j) % 2 else 1]:
                yield budget, key, arm, prompt


def plan(root, cases):
    ref = q.load(Path("docs/harness/measurements.json"))
    if q.checksum(trials.H04) != ref["sha256"]["h04"]:
        raise ValueError("expected frozen H04")
    bundle = q.load(trials.BUNDLE / "manifest.json")
    if (
        bundle["purpose"] != "diagnostic"
        or bundle["approved"]
        or (q.checksum(trials.BUNDLE / "weights.bin") != bundle["weights"])
    ):
        raise ValueError("expected diagnostic")
    files = [
        __file__,
        trials.__file__,
        q.__file__,
        q.agent.__file__,
        q.rust_agent.__file__,
        q.gym.__file__,
        GUARD,
        trials.CLI,
        trials.H04,
        root / "server",
        trials.BUNDLE / "manifest.json",
    ]
    return {
        "scope": "public development only",
        "seed": 11,
        "limits": LIMITS,
        "datasets": q.FILES,
        "image": q.IMAGE,
        "sha256": {Path(p).name: q.checksum(Path(p)) for p in files},
        "tasks": [[s, k, q.digest([p, t])] for s, k, p, t, _ in cases],
        "order": {
            mode: [[b, k, a] for b, k, a, _ in jobs(mode, cases)] for mode in ARMS
        },
        "model": {
            k: ref["config"][k]
            for k in ("ngram", "kv", "seq_ctx", "seqs", "spec_depth", "sampling")
        },
    }


def freeze(out, spec, cases):
    out.mkdir()
    q.write(out / "plan.json", spec)
    for _, _, _, tests, gold in cases:
        if not q.grade(gold.encode(), tests) or q.grade(b"", tests):
            raise ValueError("invalid controls")
    q.write(out / "controls.json", q.digest(spec))


def check(out, spec):
    if q.load(out / "plan.json") != spec or q.load(out / "controls.json") != q.digest(
        spec
    ):
        raise ValueError("changed plan or missing controls")


def admission(mode):
    clock = (trials.GPU / "power_dpm_force_performance_level").read_text().strip()
    if clock != "high" or os.environ["AMD_ENGINE_DEVICE"] != "7900 XTX":
        raise RuntimeError("expected XTX guard")
    logs = subprocess.check_output(
        [
            "journalctl",
            "-k",
            "--since",
            "@" + os.environ["DECISION_START"],
            "--no-pager",
        ]
    )
    if re.search(
        rb"gpu reset|ring .*tim(e|ed)out|amdgpu.*(fault|error)", logs, re.IGNORECASE
    ):
        raise RuntimeError("GPU diagnostic stop")
    if mode == "http":
        with q.agent.post(q.URL, "unload", {}, 60) as response:
            if not json.load(response)["ok"]:
                raise RuntimeError("unload failed")
    q.wait_for_release()


def run(root, out, mode, cases, resume):
    if mode == "http":
        if Path(os.environ["DECISION_SERVER"]).resolve() != (root / "server").resolve():
            raise ValueError("wrong server")
    elif os.getenv("DECISION_SERVER"):
        raise ValueError("unexpected server")
    (out / mode).mkdir(exist_ok=resume)
    for budget, key, arm, prompt in jobs(mode, cases):
        dest = out / mode / budget / key / arm
        if dest.exists():
            if not resume or q.load(dest / "checkpoint.json") != q.checkpoint(dest):
                raise ValueError("unverified job")
            continue
        limits = LIMITS[budget]
        admission(mode)
        dest.mkdir(parents=True)
        if arm in {"A", "B", "C-pipe"}:
            row, code = trials.remote(arm, prompt, limits)
        else:
            row, code = trials.local(arm, prompt, limits, dest)
        if mode == "http":
            with urllib.request.urlopen(q.URL + "/health", timeout=5) as response:
                if not json.load(response)["loaded"]:
                    raise RuntimeError("model not loaded")
        q.write(dest / "solution.py", code)
        q.write(
            dest / "record.json",
            dict(row, arm=arm, key=key, budget=budget, clock="high"),
        )
        q.write(dest / "checkpoint.json", q.checkpoint(dest))
        print(budget, key[:8], arm, row["stop"], row["generated"], flush=True)


def records(out, cases):
    for mode in ARMS:
        for budget, key, arm, _ in jobs(mode, cases):
            dest = out / mode / budget / key / arm
            if q.checkpoint(dest) != q.load(dest / "checkpoint.json"):
                raise ValueError("changed job")
            row = q.load(dest / "record.json")
            if (row["budget"], row["key"], row["arm"], row["clock"]) != (
                budget,
                key,
                arm,
                "high",
            ):
                raise ValueError("unexpected job")
            if (row["generated"] or 0) > LIMITS[budget]["generated"]:
                raise ValueError("over budget")
            yield dest, row


def grade(out, cases):
    submissions = list(records(out, cases))
    tests = {k: t for _, k, _, t, _ in cases}
    results = []
    for dest, row in submissions:
        passed = q.grade((dest / "solution.py").read_bytes(), tests[row["key"]])
        results.append(dict(passed=passed, **q.checkpoint(dest)))
    q.write(out / "grades.json", results)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("action", choices=["freeze", *ARMS, "grade"])
    parser.add_argument("--resume", action="store_true")
    args = parser.parse_args()
    cases = list(cohort())
    out = args.root / "matrix"
    spec = plan(args.root, cases)
    if args.action == "freeze":
        freeze(out, spec, cases)
    else:
        check(out, spec)
        if (out / "grades.json").exists():
            raise ValueError("already graded")
        if args.action == "grade":
            grade(out, cases)
        else:
            run(args.root, out, args.action, cases, args.resume)


if __name__ == "__main__":
    os.umask(0o077)
    main()
