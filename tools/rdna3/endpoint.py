"""Use the project's unmodified identity checks on diagnostic auto-clock endpoint runs."""
import csv
from pathlib import Path
import runpy
from statistics import median
import sys

compare = runpy.run_path(str(Path(__file__).resolve().parents[1] / "compare-xtx.py"))


def rows(paths):
    if not paths or len(paths) % 2:
        raise ValueError("Provide pairs of baseline and candidate JSONL files")
    reference = None
    for i, path in enumerate(paths):
        signature, data = compare["read"](Path(path), power="auto")
        if reference is None:
            reference = (signature, data)
        compare["matched"](*reference, signature, data)
        if i % 2 == 0:
            baseline = data
            continue
        for prompt, _ in signature["workloads"]:
            for key in compare["METRICS"]:
                x, y = ([row[key] for row in arm if row["prompt"] == prompt]
                        for arm in (baseline, data))
                delta = [100*(b/a-1) for a,b in zip(x,y,strict=True)]
                yield [i//2+1, prompt, key, len(x),
                       *[round(v, 4) for v in (median(x),median(y),min(delta),median(delta),max(delta))]]


if __name__ == "__main__":
    data = list(rows(sys.argv[1:]))
    w = csv.writer(sys.stdout, lineterminator="\n")
    w.writerow(["pair","prompt","metric","n","base","trial","min_pct","median_pct","max_pct"])
    w.writerows(data)
