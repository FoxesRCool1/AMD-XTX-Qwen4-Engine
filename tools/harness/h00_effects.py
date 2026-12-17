#!/usr/bin/env python3
"""T01 to T08 of todo/2026-12-16-h00.md (step 05): does the program do anything nobody asked for?

  python3 -B tools/harness/h00_effects.py CLI SERVER [--blink CLI SERVER] [--checkout DIR] [--card] [--only T01,T03] [--out FILE]

CLI, SERVER  `crimson` and `crimson-server` of a build state
--blink      the same two built with cli/native,cli/blink,server/blink
--checkout   a clean checkout of that state: T05 and T06 build it once under observation
--card       repeat T02, T04 and T08 with the real model. The card has to be free

Everything runs in the private environment of h00_lab.py under its observer. What each command may read,
write, start and ask is fixed in h00_contract.py. Exit 1 after a FAIL, otherwise 3 if something is OPEN.
"""

import argparse
import os
import pathlib
import sys

import h00_effects_build as build
import h00_effects_card as card
import h00_effects_commands as commands
import h00_effects_data as data
import h00_effects_model as model_tests
import h00_effects_trust as trust
from h00_checks import finish
from h00_control_cli import MODEL


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("cli", type=pathlib.Path)
    parser.add_argument("server", type=pathlib.Path)
    parser.add_argument(
        "--blink", type=pathlib.Path, nargs=2, metavar=("CLI", "SERVER")
    )
    parser.add_argument("--checkout", type=pathlib.Path)
    parser.add_argument("--card", action="store_true")
    parser.add_argument("--only", default="")
    parser.add_argument("--out", type=pathlib.Path)
    args = parser.parse_args()
    cli, srv = args.cli.resolve(), args.server.resolve()
    blink = args.blink and [p.resolve() for p in args.blink]
    model = pathlib.Path(os.environ.get("AMD_ENGINE_MODEL") or MODEL).resolve()
    parts = {
        "T01": lambda: (
            model_tests.no_model(cli, srv, model),
            model_tests.wrong_models(cli, srv, model),
            model_tests.optional_blink(cli, srv, model, blink),
        ),
        "T02": lambda: model_tests.settings(cli, srv, model),
        "T03": lambda: (commands.contract(cli, srv, model), commands.leftovers(cli)),
        "T04": lambda: (commands.offline(cli, srv, model), trust.promisor(cli)),
        "T06": lambda: data.terminal_config(cli, model),
        "T07": lambda: (
            trust.projects(cli),
            trust.remote_program(cli),
            trust.extensions(cli),
            trust.without_bwrap(cli),
        ),
        "T08": lambda: data.markers(cli),
    }
    if args.checkout:
        checkout = args.checkout.resolve()
        parts["T05"] = lambda: (build.downloads(checkout), build.build(checkout))
    if args.card:
        native = blink and blink[0]
        parts["card"] = lambda: (
            card.metadata(srv, model),
            card.starting(cli, srv, native, model),
            card.logs(cli, srv, model),
            card.weights(model),
        )
    chosen = [x for x in args.only.split(",") if x] or list(parts)
    for name in chosen:
        parts[name]()
    sys.exit(finish(args.out))


if __name__ == "__main__":
    main()
