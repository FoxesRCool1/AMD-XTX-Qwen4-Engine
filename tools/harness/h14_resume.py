"""Continue a single H14 host interruption between trials, never a GPU fault."""

import argparse
import os
import subprocess
import sys
from pathlib import Path

import h14
import h14_report as report
import quality as q


def partial(root, plan, n):
    if q.load(root / "plan.json") != plan:
        raise ValueError("changed plan")
    _, runs = report.verified(root, n)
    if q.load(root / "resume.json") != report.checkpoint(root, runs, n):
        raise ValueError("changed checkpoint")
    block = plan["blocks"][n // 10]
    server = os.getenv("DECISION_SERVER")
    if block["mode"] == "http":
        if not server or Path(server).resolve() != (root / "server").resolve():
            raise ValueError("wrong server")
    elif server:
        raise ValueError("unexpected server")
    tasks = h14.cases()
    for key, arm in block["jobs"][n % 10 :]:
        folder = root / block["name"] / key
        folder.mkdir(parents=True, exist_ok=True)
        h14.execute(root, folder / arm, block["mode"], key, arm, tasks[key])


def resume(root, n):
    if not 0 < n < 60 or n % 10 == 0:
        raise ValueError("expected an interruption within a block")
    if (root / "resume.json").exists() or (root / "grades.json").exists():
        raise ValueError("already resumed or graded")
    plan, runs = report.verified(root, n)
    if len(list(root.rglob("history.sqlite"))) != n:
        raise ValueError("unaccounted history")
    q.write(root / "resume.json", report.checkpoint(root, runs, n))
    print("verified", n, "trials", flush=True)
    for i, block in enumerate(plan["blocks"][n // 10 :]):
        name = block["name"]
        suffix = "" if i else "-resume"
        guard = root / ("guard-" + name + suffix)
        if guard.exists() or (i and (root / name).exists()):
            raise ValueError("existing results")
        cmd = [h14.__file__, root, "block", name] if i else [__file__, root, str(n), "--partial"]
        server = root / "server" if block["mode"] == "http" else "native"
        q.wait_for_release()
        subprocess.run(
            ["bash", h14.matrix.GUARD, server, guard, sys.executable, *cmd],
            env=dict(os.environ, HARNESS_CLI=str((root / "after-cli").resolve())),
            check=True,
        )
        report.guard(root, block, plan, suffix)
        if (h14.trials.GPU / "power_dpm_force_performance_level").read_text().strip() != "auto":
            raise RuntimeError("clock restoration failed")
        print(name, "guard clean, clocks auto", flush=True)


if __name__ == "__main__":
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("completed", type=int)
    parser.add_argument("--partial", action="store_true")
    args = parser.parse_args()
    if args.partial:
        partial(args.root, h14.plan(args.root), args.completed)
    else:
        resume(args.root, args.completed)
