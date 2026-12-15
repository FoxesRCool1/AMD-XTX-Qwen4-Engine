"""Aggregate isolated A/B/A kernel probes. Positive deltas mean lower latency."""
import csv
import json
from pathlib import Path
from statistics import median
import sys


def rows(paths):
    for path in paths:
        for line in Path(path).read_text().splitlines():
            if not line.startswith("RESULT "):
                continue
            row = json.loads(line[7:])
            samples = row.pop("aba_us")
            if len(samples) < 7:
                raise ValueError(f"{path} has incomplete samples")
            row["triples"] = len(samples)
            for i, clock in enumerate(("gpu", "wall")):
                base = [(a[i] + c[i]) / 2 for a, _, c in samples]
                trial = [b[i] for _, b, _ in samples]
                delta = [100 * (a - b) / a for a, b in zip(base, trial)]
                row.update({clock + "_" + name: round(value, 3) for name, value in (
                    ("base_us", median(base)), ("trial_us", median(trial)),
                    ("min_pct", min(delta)), ("median_pct", median(delta)), ("max_pct", max(delta)))})
            yield row


if __name__ == "__main__":
    data = list(rows(sys.argv[1:]))
    if not data:
        raise SystemExit("No probe rows")
    writer = csv.DictWriter(sys.stdout, list(data[0]), lineterminator="\n")
    writer.writeheader()
    writer.writerows(data)
