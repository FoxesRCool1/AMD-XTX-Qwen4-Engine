"""H14 paired trajectory check. Public development tasks on the guarded local XTX."""

import argparse
import contextlib
import os
import subprocess
import sys
import time
from pathlib import Path

import demo
import h12_matrix as matrix
import h12_trials as trials
import quality as q

LIMITS = matrix.LIMITS["tokens"]
SEED = 11
BINS = {"before": "before-cli", "stable": "after-cli"}


def cases():
    return {"demo": None, **{key: prompt for _, key, prompt, _, _ in matrix.cohort()}}


def schedule(tasks):
    # Reverse both block and within-pair order. The first pair is a short demo check.
    for rep in range(3):
        for mode in ("http", "native")[:: (-1 if rep % 2 else 1)]:
            jobs = []
            for i, key in enumerate(tasks):
                reverse = (i + rep + (mode == "native")) % 2
                for arm in list(BINS)[:: (-1 if reverse else 1)]:
                    jobs.append([key, arm])
            yield {"name": f"{rep + 1}-{mode}", "mode": mode, "jobs": jobs}


def plan(root):
    tasks = cases()
    h12 = q.load(Path("docs/harness/h12-recheck.json"))["manifest"]
    files = [root / p for p in (*BINS.values(), "server")]
    files.extend(
        [
            Path(__file__),
            Path(demo.__file__),
            Path(matrix.__file__),
            Path(trials.__file__),
            Path(q.__file__),
            matrix.GUARD,
        ]
    )
    hashes = {p.name: q.checksum(p) for p in files}
    if (
        hashes["before-cli"] != h12["sha256"]["final-cli"]
        or hashes["server"] != h12["sha256"]["server"]
    ):
        raise ValueError("unexpected H12 baseline")
    return {
        "sha256": hashes,
        "model": h12["model"],
        "datasets": q.FILES,
        "seed": SEED,
        "limits": LIMITS,
        "prompts": {k: q.digest(v) for k, v in tasks.items()},
        "blocks": list(schedule(tasks)),
    }


def flags(arm, mode):
    result = [
        "--tokens",
        str(LIMITS["generated"]),
        "--per-call",
        str(LIMITS["call"]),
        "--rounds",
        str(LIMITS["rounds"]),
        "--seconds",
        str(LIMITS["seconds"]),
        "--seed",
        str(SEED),
    ]
    if mode == "native":
        result += ["--seqs", "1", "--ctx", "131072", "--kv", "q8"]
    if arm == "stable":
        result.append("--stable-tool-results")
    return result


def execute(root, dest, mode, key, arm, prompt):
    cli = root / BINS[arm]
    args = flags(arm, mode)
    matrix.admission(mode)
    started = time.monotonic()
    if key == "demo":
        with (dest.parent / (arm + ".log")).open("x") as log, contextlib.redirect_stdout(log):
            demo.run(cli, mode, dest, args)
        result = q.load(dest / "result.json")
        row = {"stop": "complete", "generated": result["counters"]["generated"]}
    else:
        dest.mkdir()
        state, work = dest / "state", dest / "project"
        work.mkdir()
        (work / "solution.py").touch()
        cmd = [
            cli,
            "agent",
            "run",
            "--json",
            "--workspace",
            work,
            "--mode",
            "isolated-edit",
            "--check",
            "python",
            "--backend",
            mode,
            "--port",
            "18971",
            "--effort",
            "high",
            *args,
            "--",
            prompt,
        ]
        with (dest / "engine.log").open("xb") as log, (dest / "output").open("xb") as answer:
            process = subprocess.run(
                cmd,
                env=dict(os.environ, AMD_AGENT_HOME=str(state.resolve())),
                stdout=answer,
                stderr=log,
                timeout=LIMITS["seconds"] + 90,
                check=False,
            )
        if list(work.iterdir()) != [work / "solution.py"] or (work / "solution.py").read_bytes():
            raise ValueError("original workspace changed")
        row, code = trials.history(
            state, "C" if mode == "http" else "D", process.returncode, LIMITS
        )
        if row["generated"] > LIMITS["generated"]:
            raise ValueError("token budget exceeded")
        q.write(dest / "solution.py", code)
    if (trials.GPU / "power_dpm_force_performance_level").read_text().strip() != "high":
        raise RuntimeError("lost clock setting")
    row.update(
        clock="high",
        mode=mode,
        arm=arm,
        key=key,
        wall_s=time.monotonic() - started,
        binary=q.checksum(cli),
    )
    q.write(dest / "record.json", row)
    print(dest.parent.parent.name, key[:8], arm, row["stop"], row["generated"], flush=True)


def block(root, spec, name):
    tasks = cases()
    (item,) = (b for b in spec["blocks"] if b["name"] == name)
    mode = item["mode"]
    if mode == "http":
        if Path(os.environ["DECISION_SERVER"]).resolve() != (root / "server").resolve():
            raise ValueError("wrong server")
    elif os.getenv("DECISION_SERVER"):
        raise ValueError("unexpected server")
    dest = root / name
    dest.mkdir()
    for key, arm in item["jobs"]:
        folder = dest / key
        folder.mkdir(exist_ok=True)
        execute(root, folder / arm, mode, key, arm, tasks[key])


def run(root, spec):
    if (root / "plan.json").exists():
        raise ValueError("use a fresh directory")
    q.write(root / "plan.json", spec)
    for item in spec["blocks"]:
        name = item["name"]
        guard = root / ("guard-" + name)
        server = root / "server" if item["mode"] == "http" else "native"
        if guard.exists() or (root / name).exists():
            raise ValueError("existing block")
        q.wait_for_release()
        subprocess.run(
            ["bash", matrix.GUARD, server, guard, sys.executable, __file__, root, "block", name],
            env=dict(os.environ, HARNESS_CLI=str((root / BINS["stable"]).resolve())),
            check=True,
        )
        if (guard / "diagnostic.log").read_bytes():
            raise RuntimeError("GPU diagnostic stop")
        if (trials.GPU / "power_dpm_force_performance_level").read_text().strip() != "auto":
            raise RuntimeError("clock restoration failed")
        print(name, "guard clean, clocks auto", flush=True)


if __name__ == "__main__":
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("action", choices=("run", "block"))
    parser.add_argument("name", nargs="?")
    args = parser.parse_args()
    spec = plan(args.root)
    if args.action == "run":
        run(args.root, spec)
    else:
        if q.load(args.root / "plan.json") != spec:
            raise ValueError("changed plan")
        block(args.root, spec, args.name)
