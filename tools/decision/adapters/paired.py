#!/usr/bin/env python3
"""Single-use operator runner. The site provides an independently reviewed isolation driver.

The hashed grader executable is the operator's trusted VM/CI bridge. It never runs in a
task VM. No statement, model-generated command or task-supplied path is an argument.
"""

import argparse
import os
import subprocess
from pathlib import Path

from adapters.private import allocation, check_arm, create, read, verify


def paired(root, expected):
    allow = verify(root, expected)
    pool = allocation(root, allow["count"], allow["suite"])
    work = root / "private"
    trials = work / "trials"
    trials.mkdir()
    rows = []
    for i, t in enumerate(pool):
        order = ["baseline", "candidate"]
        if t["candidate_first"]:
            order.reverse()
        row = {"key": t["key"], "group": t["group"], "release": expected}
        for system in order:
            verify(root, expected)
            path = trials / str(i) / system
            path.mkdir(parents=True)
            with (path / "driver.log").open("xb") as log:
                subprocess.run(
                    [
                        root.resolve() / "grader",
                        "--release",
                        expected,
                        "--index",
                        str(i),
                        "--system",
                        system,
                        "--output",
                        path.resolve(),
                    ],
                    cwd=root,
                    stdout=log,
                    stderr=log,
                    check=True,
                )
            evidence = path / "verified.json"
            if evidence.is_symlink() or not evidence.is_file():
                raise ValueError("no independent verifier output")
            result = read(evidence)
            if set(result) != {
                "release",
                "index",
                "system",
                "seed",
                "isolated",
                "verified",
                "metrics",
            } or (
                type(result["index"]) is not int
                or result["index"] != i
                or result["system"] != system
                or type(result["seed"]) is not int
                or result["seed"] != t["seed"]
                or result["release"] != expected
                or result["isolated"] is not True
                or result["verified"] is not True
            ):
                raise ValueError("wrong trial or unverified result")
            check_arm(result["metrics"], allow["suite"])
            row[system] = result["metrics"]
        rows.append(row)
    verify(root, expected)
    create(work / "pairs.json", rows)


if __name__ == "__main__":
    os.umask(0o077)
    parser = argparse.ArgumentParser()
    parser.add_argument("--release", required=True)
    paired(Path.cwd(), parser.parse_args().release)
