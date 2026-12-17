#!/usr/bin/env python3
"""Places that assume the current model, its formats or its card (todo/2026-12-16-h00.md, MA01).

  python3 -B tools/harness/h00_model.py CHECKOUT >model.json

Text matches in production code without test modules. Areas that exist to run this model (engine, gpu,
kernels, ...) only get counts. Everywhere else each place is listed, because there it has to be
justified, moved behind an adapter or made a setting.
"""

import collections
import json
import pathlib
import re
import subprocess
import sys

RULES = {
    "model name": r"(?i)\bqwen\w*",
    "role or stop marker": r"<\|(?:im_start|im_end|endoftext|vision_start|vision_end|image_pad|video_pad)\|>",
    "thinking or tool tag": r"</?(?:think|tool_call|tool_response|function|parameter)\b[=>]?",
    "context size": r"\b(?:262_?144|131_?072|98_?304|65_?536)\b",
    "fixed token count": r"\b(?:248_?320|40_?960|106_?496)\b",
    "recurrent or draft state": r"\b(?i:gdn|mtp|ple|ngram|nextn)(?:_\w+)?\b",
    "cache precision": r"\b(?:kv_q8|q8_0|Q8_0|q8)\b",
    "vision input": r"\b(?i:mmproj|image_tokens|image_pad|projector)\b",
    "card": r"(?i)\b(?:rx ?7900|gfx11\w*|radv|rdna3|xtx)\b",
}
BACKEND = {
    "crates/engine",
    "crates/gpu",
    "crates/reference",
    "crates/quant",
    "crates/vision",
    "crates/model",
    "kernels",
}


def main():
    root = pathlib.Path(sys.argv[1]).resolve()
    sys.path.insert(0, str(pathlib.Path(__file__).parent))
    from h00_scope import area, kind, without_tests

    def git(*args):
        return subprocess.run(
            ["git", *args], cwd=root, check=True, capture_output=True, text=True
        ).stdout

    counts = collections.defaultdict(collections.Counter)
    places = []
    for path in git("ls-files", "crates", "kernels", "configs").split("\n"):
        if kind(path) not in ("production", "data") or not path.endswith(
            (".rs", ".py", ".txt", ".json", ".tsv", ".toml", ".comp", ".glsl")
        ):
            continue
        text = (root / path).read_text()
        lines = without_tests(text) if path.endswith(".rs") else text.split("\n")
        for number, line in enumerate(lines, 1):
            bare = line.strip()
            if not bare or (
                path.endswith((".rs", ".comp", ".glsl")) and bare.startswith("//")
            ):
                continue
            for rule, pattern in RULES.items():
                if found := re.search(pattern, bare):
                    counts[area(path)][rule] += 1
                    if area(path) not in BACKEND:
                        places.append(
                            {
                                "place": f"{path}:{number}",
                                "rule": rule,
                                "match": found[0],
                                "text": bare[:120],
                            }
                        )
    report = {
        "commit": git("rev-parse", "HEAD").strip(),
        "estimated": "text matches, one per rule and line",
        "counts": {a: dict(sorted(c.items())) for a, c in sorted(counts.items())},
        "places": places,
    }
    json.dump(report, sys.stdout, ensure_ascii=False, indent=1)
    print()


if __name__ == "__main__":
    main()
