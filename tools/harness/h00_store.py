#!/usr/bin/env python3
"""T11, T12 and T18 of todo/2026-12-16-h00.md (step 07): history, upgrade, recovery and cleanup of sessions.

  python3 -B tools/harness/h00_store.py CLI [--old DIR] [--only upgrade,damage,cleanup,growth] [--out FILE]

--old   directory with `crimson` of older commits, named v2, v3, v4, v4-pins, v5 and v6. They open what the
        upgrade kept, and have to refuse what it wrote. Without them those checks are OPEN

Sessions come from h00_store_fixtures.py or are made here. Every comparison uses its own look at the database
and a manifest of all files, never what the program reports about itself. No GPU, no model.
Exit 1 after a FAIL, otherwise 3 if something is OPEN.
"""

import argparse
import pathlib
import sys

import h00_store_cleanup as cleanup
import h00_store_damage as damage
import h00_store_growth as growth
import h00_store_upgrade as upgrade
from h00_checks import finish


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("cli", type=pathlib.Path)
    parser.add_argument("--old", type=pathlib.Path)
    parser.add_argument("--only", default="upgrade,damage,cleanup,growth")
    parser.add_argument("--out", type=pathlib.Path)
    args = parser.parse_args()
    cli, old = args.cli.resolve(), args.old and args.old.resolve()
    parts = {
        "upgrade": lambda: upgrade.run(cli, old),
        "damage": lambda: damage.run(cli),
        "cleanup": lambda: (cleanup.run(cli), growth.told(cli)),
        "growth": lambda: growth.growth(cli),
    }
    for name in args.only.split(","):
        parts[name]()
    sys.exit(finish(args.out))


if __name__ == "__main__":
    main()
