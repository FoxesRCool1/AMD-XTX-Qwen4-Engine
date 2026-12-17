"""Check both cache and output identity before comparing any numbers."""

import json
import statistics
import sys
from pathlib import Path

from common import write

ROOT = Path("runs/decision/xtx")
STRONG = (
    "prompt",
    "seed",
    "text_hash",
    "predicted_n",
    "finish_reason",
    "cache_n",
    "prompt_n",
    "draft_n",
    "draft_n_accepted",
)


def report(tags):
    summary = {}
    for suite in ("cold", "warm"):

        def rows(tag, suite=suite):
            return [
                r
                for r in map(json.loads, (ROOT / tag / (suite + ".jsonl")).read_text().splitlines())
                if r["type"] == "row"
            ]

        base = rows("ref1")
        for tag in tags:
            candidate = rows(tag)
            errors = [
                (x["prompt"], x["seed"], k)
                for x, y in zip(base, candidate, strict=True)
                for k in STRONG
                if x[k] != y[k]
            ]
            stats = summary.setdefault(tag, {})
            stats[suite] = {"differences": errors}
            if errors:
                continue
            for prompt in ("copy", "long", "reason"):
                v = [r for r in candidate if r["prompt"] == prompt]
                group = {
                    k: round(statistics.median(r[k] for r in v if r[k] is not None), 3)
                    for k in (
                        "tok_s",
                        "ttft_ms",
                        "prompt_ms",
                        "wall_s",
                        "cache_n",
                        "prompt_n",
                        "total_ms",
                    )
                }
                if suite == "cold":
                    group["prompt_tps"] = round(statistics.median(r["prompt_tps"] for r in v), 3)
                for k in ("vram_used_mib", "gtt_used_mib"):
                    group[k] = max(r["gpu"][k] for r in v)
                stats[suite][prompt] = group
            print(tag, suite, len(errors))
    write(ROOT / "summary.json", summary)
    return summary


if __name__ == "__main__":
    report(sys.argv[1:])
