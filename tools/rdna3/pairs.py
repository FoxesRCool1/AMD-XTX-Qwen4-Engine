"""Summarize the committed decode test. Positive values mean higher throughput."""
import csv
import json
from collections import defaultdict
from statistics import median
import sys


def summarize(lines):
    groups = defaultdict(list)
    for line in lines:
        if line.startswith("PAIR "):
            row = json.loads(line[5:])
            groups[row["case"], row["prompt"], row["seed"]].append(row)
    samples = defaultdict(list)
    series = None
    for (name, length, seed), rows in groups.items():
        arms = {r["arm"] for r in rows}
        control = rows[0]["arm"]
        if series is None:
            series = (control, arms)
        if len(rows) != 5 or len(arms) != 3 or (control, arms) != series:
            raise ValueError((name, seed))
        if len({(r["rounds"], r["accepted"], r["drafted"]) for r in rows}) != 1:
            raise ValueError("unmatched work")
        for i in (0, 2):
            a, b, c = rows[i:i+3]
            if a["arm"] != control or c["arm"] != control or b["arm"] == control:
                raise ValueError("unbracketed comparison")
            samples[name, length, control, b["arm"]].append((a, b, c))
    if len(samples) != 12:
        raise ValueError("incomplete workload")
    for (name, length, control, arm), triples in samples.items():
        if {b["seed"] for _, b, _ in triples} != set(range(1, 8)):
            raise ValueError("missing seed")
        row = dict(case=name, tokens=length, control=control, arm=arm, pairs=len(triples))
        for clock in ("wall_s", "gpu_s", "prompt_s", "first_s"):
            base = [(a[clock] + c[clock])/2 for a, _, c in triples]
            trial = [b[clock] for _, b, _ in triples]
            delta = [100 * (a / b - 1) for a, b in zip(base, trial)]
            for key, value in (("base", median(base)), ("trial", median(trial)),
                               ("min_pct", min(delta)), ("median_pct", median(delta)),
                               ("max_pct", max(delta))):
                row[clock + "_" + key] = round(value, 6)
        yield row


if __name__ == "__main__":
    data = list(summarize(sys.stdin))
    w = csv.DictWriter(sys.stdout, list(data[0]), lineterminator="\n")
    w.writeheader()
    w.writerows(data)
