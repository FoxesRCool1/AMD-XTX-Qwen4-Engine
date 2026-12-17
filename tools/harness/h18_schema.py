"""Measure the rendered schema overhead on a fixed text request with the local GGUF."""

import argparse
import json
import re
import subprocess
from pathlib import Path


def measure(cli, schemas):
    req = {"messages": [{"role": "user", "content": "Inspect the project."}]}

    def tokens():
        rendered = subprocess.check_output(
            [cli, "render"], input=json.dumps(req), text=True
        )
        return int(re.search(r"\n---\n(\d+) tokens:", rendered)[1])

    empty = tokens()
    req["tools"] = schemas
    full = tokens()
    return {"without_tools": empty, "with_tools": full, "overhead": full - empty}


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("cli", type=Path)
    p.add_argument("schemas", type=Path)
    args = p.parse_args()
    print(json.dumps(measure(args.cli, json.loads(args.schemas.read_text()))))
