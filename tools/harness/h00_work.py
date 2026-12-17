#!/usr/bin/env python3
"""T09 and T10 of todo/2026-12-16-h00.md (step 06): the work of the user survives whatever the agent does.

  python3 -B tools/harness/h00_work.py CLI [--only T09,T10] [--out FILE]

CLI is `crimson` of a build state. T09 compares a project with open work of every kind before and after a
session: files with inode and time, index, stash, branches, remote. T10 lets a second editor save, delete or
hold the file at an exact system call of `apply`, stops the program at each of its steps and lets single
calls fail. After each case either the old or the new file is complete and no foreign change is gone without
a message. No GPU, no model. Exit 1 after a FAIL, otherwise 3 if something is OPEN.
"""

import argparse
import pathlib
import sys

import h00_work_apply as apply
import h00_work_guards as guards
import h00_work_project as project
from h00_checks import finish


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("cli", type=pathlib.Path)
    parser.add_argument("--only", default="T09,T10")
    parser.add_argument("--out", type=pathlib.Path)
    args = parser.parse_args()
    parts = {"T09": project.PARTS, "T10": apply.PARTS + guards.PARTS}
    for name in args.only.split(","):
        for part in parts[name]:
            part(args.cli.resolve())
    sys.exit(finish(args.out))


if __name__ == "__main__":
    main()
