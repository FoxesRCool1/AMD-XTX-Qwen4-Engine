"""Cross-check free MTP answers, original labels and the two forced traces."""

import json
import math
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import lq_report
from lq2_cases import FROZEN, suite


def paired(a, b):
    pairs = list(zip(a, b, strict=True))
    if any(x["case"] != y["case"] for x, y in pairs):
        raise ValueError("unmatched requests")
    wins = sum(y["exact"] and not x["exact"] for x, y in pairs)
    losses = sum(x["exact"] and not y["exact"] for x, y in pairs)
    n = wins + losses
    p = min(1.0, 2 * sum(math.comb(n, i) for i in range(min(wins, losses) + 1)) / 2**n)
    return (
        sum(x["exact"] for x, y in pairs),
        sum(y["exact"] for x, y in pairs),
        wins,
        losses,
        p,
    )


def compare(path):
    raw = (FROZEN / "dev.json").read_bytes()
    plan = json.loads(raw)

    def load(f):
        config, rows = lq_report.check_run(f, plan, suite.sha(raw))
        cfg = config["meta"]["engine"]
        if (
            cfg["kv"],
            cfg["prefill_format"],
            cfg["prefill_chunk_tokens"],
            cfg["spec_depth"],
        ) != ("q8_0", "f16", 2048, 2):
            raise ValueError("wrong engine settings")
        return rows

    old = load(path / "original.jsonl")
    new = load(path / "rounded.jsonl")
    for a, b in [
        (old, load(FROZEN / "first.jsonl")),
        (old, load(FROZEN / "second.jsonl")),
        (new, load(path / "repeat.jsonl")),
    ]:
        if any(
            lq_report.signature(x) != lq_report.signature(y)
            for x, y in zip(a, b, strict=True)
        ):
            raise ValueError("unstable answers")
    a, b = ([r for r in run if not r["replay"]] for run in (old, new))
    print("Successful replay checks including cache repeats", len(old))
    print("Group, n, original, rounded, gains, losses, nominal paired sign p")
    for label in [
        "all",
        *(r["archive"] for r in plan["archives"]),
        *sorted({r["kind"] for r in a}),
    ]:

        def subset(rows, label=label):
            return [
                r
                for r in rows
                if label in ("all", r["case"].rsplit("-", 1)[0], r["kind"])
            ]

        x, y = subset(a), subset(b)
        print(label, len(x), *paired(x, y))

    def lines(name):
        return [json.loads(line) for line in (path / name).read_bytes().splitlines()]

    cases = lines("cases.jsonl")
    ids = {r["id"] for r in cases}
    matched = [[r for r in data if r["case"] in ids] for data in (a, b)]
    print("matched", len(ids), *paired(*matched))
    changes = []
    for src, dst, x, y in zip(
        lines("gold.jsonl"), lines("rounded-gold.jsonl"), *matched, strict=True
    ):
        if not src["case"] == dst["case"] == x["case"] == y["case"]:
            raise ValueError("unaligned predictions")
        if src["steps"][0]["top"] != dst["steps"][0]["top"]:
            changes.append(
                (
                    src["case"],
                    src["steps"][0]["top"],
                    dst["steps"][0]["top"],
                    x["exact"],
                    y["exact"],
                )
            )
    print("Changes of first greedy token", len(changes))
    for change in changes:
        print(*change)
    for exact in (True, False):
        rows = [r for r in cases if r["exact"] == exact]
        print(
            "Original exact",
            exact,
            "open threshold counts",
            [
                sum(n <= k for r in rows for n in r["value_stage"]["open"]["width"])
                for k in (512, 1024, 2048)
            ],
        )
    differences = []
    for pair in range(1, 25):
        x, y = sorted(
            [r for r in cases if r["pair"] == pair], key=lambda r: not r["exact"]
        )
        differences.append(
            x["value_stage"]["open"]["full_seen"]
            - y["value_stage"]["open"]["full_seen"]
        )
    print(
        "Pairs with more/equal/fewer fully selected values on success",
        sum(x > 0 for x in differences),
        differences.count(0),
        sum(x < 0 for x in differences),
    )


if __name__ == "__main__":
    compare(Path(sys.argv[1]))
