"""Check the actual Cargo build stream before distributing CLI and server."""

import argparse
import json
import sys
from pathlib import Path

CRATES = Path(__file__).resolve().parents[2] / "crates"
REQUIRED = {"cli", "agent", "routing", "decision", "server", "engine", "gpu"}


def verify(lines, policy):
    seen = {}
    binaries = set()
    finished = False
    for line in lines:
        msg = json.loads(line)
        if msg["reason"] == "build-finished":
            finished = msg["success"]
        if msg["reason"] != "compiler-artifact":
            continue
        root = Path(msg["manifest_path"]).parent
        if root.parent != CRATES:
            continue
        name = root.name
        expected = ["blocking-wait"] if (name, policy) == ("gpu", "blocking") else []
        if msg["features"] != expected:
            sys.exit(f"unexpected release features for {name}: {msg['features']}")
        seen[name] = expected
        if msg["executable"] and msg["target"]["kind"] == ["bin"]:
            binaries.add(msg["target"]["name"])
    if (
        not finished
        or REQUIRED - seen.keys()
        or not {"crimson", "crimson-server"} <= binaries
    ):
        sys.exit("incomplete CLI and server build, refusing release")
    return {"wait": policy, "features": seen, "binaries": sorted(binaries)}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--wait", choices=["poll", "blocking"], default="poll")
    print(json.dumps(verify(sys.stdin, parser.parse_args().wait), sort_keys=True))
