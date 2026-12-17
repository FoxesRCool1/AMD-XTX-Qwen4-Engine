#!/usr/bin/env python3
"""T13 to T17 and T22 of todo/2026-12-16-h00.md (step 08): processes, output, outages and resources.

  python3 -B tools/harness/h00_run.py CLI [--only output,stop,outage,long,idle] [--seconds 600] [--out FILE]
  python3 -B tools/harness/h00_run.py CLI --card SERVER [--native CLI] [--only card,cycles,soak]

--seconds  length of the idle measurement, ten terminals at the same time
--card     the checks with the real model instead. Needs a free card
--native   client built with cli/native, for its own checks on the card
--times    load cycles and cut off answers, 100 of each. --minutes is the length of `soak`, which runs only if named

Processes, files, memory and the terminal are looked at from outside, never through what the program reports.
Exit 1 after a FAIL, otherwise 3 if something is OPEN.
"""

import argparse
import pathlib
import sys

import h00_run_card as card
import h00_run_idle as idle
import h00_run_long as long
import h00_run_outage as outage
import h00_run_output as output
import h00_run_stop as stop
from h00_checks import finish
from h00_control_cli import MODEL

HOST, CARD = "output,stop,outage,long,idle", "card,cycles"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("cli", type=pathlib.Path)
    parser.add_argument("--only", default="")
    parser.add_argument("--seconds", type=int, default=600)
    parser.add_argument("--card", type=pathlib.Path)
    parser.add_argument("--native", type=pathlib.Path)
    parser.add_argument("--times", type=int, default=100)
    parser.add_argument("--minutes", type=int, default=30)
    parser.add_argument("--out", type=pathlib.Path)
    args = parser.parse_args()
    cli, srv = args.cli.resolve(), args.card and args.card.resolve()
    native = args.native and args.native.resolve()
    parts = {
        "output": lambda: output.run(cli),
        "stop": lambda: stop.run(cli),
        "outage": lambda: outage.run(cli),
        "long": lambda: long.run(cli),
        "idle": lambda: idle.run(cli, args.seconds),
        "card": lambda: card.run(cli, srv, native, MODEL),
        "cycles": lambda: long.card(srv, MODEL, args.times),
        "soak": lambda: long.soak(srv, MODEL, args.minutes),
    }
    for name in (args.only or (CARD if srv else HOST)).split(","):
        parts[name]()
    sys.exit(finish(args.out))


if __name__ == "__main__":
    main()
