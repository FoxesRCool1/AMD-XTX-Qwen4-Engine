"""Recompute CPU summaries and verify pairing without the model or a GPU."""

import json
import math
import statistics
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import lq4_reference as cpu
import lq4_trace as trace


def reference(directory):
    runs = trace.rows()
    names = sorted(n for n in runs if n.startswith(trace.ARCHIVE))
    captured = (directory / "cpu.txt").read_text().splitlines()
    reports = (directory / "cpu.jsonl").read_text().splitlines()
    data = []
    for name, line, row in zip(names, captured, reports, strict=True):
        a, b, task = runs[name]
        r = json.loads(row)
        # Regrade the archived raw text. Full ID-to-byte validation uses
        # lq4_reference.py grade and the pinned LQ2 tokenizer.
        expected = cpu.parse(line, name, task.answers, lambda _, raw=r["raw"]: raw)
        expected.update(ids=a["ids"], original=a["exact"], rounded=b["exact"])
        if expected != r:
            raise ValueError(f"{name} inconsistent reference result")
        data.append(r)
    print(
        "CPU 80K greedy",
        len(data),
        "exact",
        sum(r["exact"] for r in data),
        "valid",
        sum(r["valid"] for r in data),
        "ended",
        sum(r["stop"] == "stop" for r in data),
    )
    for label in ["original", "rounded"]:
        print(
            label,
            "both correct, engine only, CPU only, both wrong",
            *(
                sum((r[label], r["exact"]) == flags for r in data)
                for flags in [
                    (True, True),
                    (True, False),
                    (False, True),
                    (False, False),
                ]
            ),
        )
    print("regression, CPU top ID, canonical opener rank, p, exact, text")
    for r in data:
        if r["original"] and not r["rounded"]:
            print(
                r["case"],
                r["top"],
                r["opener_rank"],
                round(math.exp(r["opener_logp"]), 6),
                r["exact"],
                r["text"],
            )


def intervene(path):
    stream = iter(path.read_text().splitlines())
    base = {}
    print("First QSA substitution, logits sampled every 32 tokens")
    print(
        "arm top_flips involving_EOG first_flip mean_KL median_KL worst_KL worst_position"
    )
    for arm in ["KV", "K", "V", "old"]:
        kl = {}
        changes = []
        eog = 0
        for t in range(31, 4096, 32):
            mode, pos, a, b, d = next(stream).split()
            if mode != arm or t != int(pos) or base.setdefault(t, a) != a:
                raise ValueError("unmatched intervention positions")
            if a != b:
                changes.append(t)
                eog += int(int(a) in cpu.EOG or int(b) in cpu.EOG)
            kl[t] = float(d)
            if not math.isfinite(kl[t]) or kl[t] < -1e-10:
                raise ValueError("invalid KL")
        if arm == "old" and (changes or max(kl.values()) > 1e-10):
            raise ValueError("unstable control")
        print(
            arm,
            len(changes),
            eog,
            changes[0] if changes else "-",
            f"{statistics.mean(kl.values()):.8g}",
            f"{statistics.median(kl.values()):.8g}",
            f"{max(kl.values()):.8g}",
            max(kl, key=kl.get),
        )
    if next(stream, None) is not None:
        raise ValueError("extra intervention positions")


if __name__ == "__main__":
    d = Path(sys.argv[1])
    intervene(d / "positions.txt")
    reference(d)
