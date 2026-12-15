"""Rank routed layers by mean distinct experts in matched round_profile windows."""
import argparse
import json
import math
from pathlib import Path
from statistics import mean

from manifest import digest


def measure(path, cols, depth):
    with path.open() as f:
        env, *rows, end = map(json.loads, f)
    if env["run"]["runner"] != "examples/round_profile" or end["type"] != "end":
        raise ValueError("need a complete examples/round_profile log")
    values = [r["distinct_per_layer"] for r in rows if r.get("kind", "width") == "width" and "distinct_per_layer" in r
              and r["cols"] == cols and (depth is None or r["depth"] == depth)]
    if not values or any(len(v) != 40 or any(not math.isfinite(x) or
                         not 8 - 1e-6 <= x <= 8 * cols + 1e-6 for x in v) for v in values):
        raise ValueError("missing or invalid per-layer samples")
    scores = list(map(mean, zip(*values, strict=True)))
    return dict(profile_sha256=digest(path), rows=len(values), cols=cols, depth=depth,
                mean_distinct=scores, order=sorted(range(40), key=scores.__getitem__))


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("profile", type=Path)
    p.add_argument("--cols", type=int, choices=(2, 3, 4), required=True)
    p.add_argument("--depth", type=int)
    p.add_argument("--csv", action="store_true", help="print only the --spill-order value")
    a = p.parse_args()
    result = measure(a.profile, a.cols, a.depth)
    print(",".join(map(str, result["order"])) if a.csv else json.dumps(result))
