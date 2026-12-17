"""Reduce sanitized samples without reading logs, prompts or local environment."""

import argparse
import itertools
import json
from pathlib import Path
from statistics import median


def rows(filename):
    return [json.loads(line) for line in Path(filename).read_text().splitlines()]


def calibration(data):
    assert len(data) == 8
    out = {}
    floors = {
        "rss": 8 << 20,
        "private": 8 << 20,
        "card_vram": 32 << 20,
        "handles": 0,
        "threads": 0,
        "temporary": 0,
    }
    for k, floor in floors.items():
        tail = [v[k] for v in data[-6:]]
        out[k] = max(floor, (max(tail) - min(tail)) * (3 if floor else 1))
    return out


def series(data, limits):
    assert [v["cycle"] for v in data] == list(range(1, 101))
    assert all(
        v["drm_fds"] == 0 and v["load_ms"] > 0 and v["predicted_n"] > 0 for v in data
    )
    assert len({v["hash"] for v in data}) == 1
    out = {}
    for kind, bound in limits.items():
        samples = [v[kind] for v in data]
        early = median(samples[10:30])
        late = median(samples[80:])
        blocks = [median(samples[i : i + 10]) for i in range(10, 100, 10)]
        rise = all(a < b for a, b in itertools.pairwise(blocks))
        out[kind] = {
            "early": early,
            "late": late,
            "delta": late - early,
            "blocks": blocks,
            "tolerance": bound,
            "review": rise or late - early > bound,
        }
    return out


def measurements(data):
    assert len(data) == 7
    warm = data[2:]
    assert [v["rep"] for v in warm] == list(range(1, 6))
    return {
        "start": data[0],
        "cold_load": data[1],
        "warm": {
            k: [v[k] for v in warm] for k in ("ttft_ms", "predicted_per_second", "hash")
        },
        "median": {
            k: median(v[k] for v in warm) for k in ("ttft_ms", "predicted_per_second")
        },
    }


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("profile", choices=["calibrate", "series", "compare"])
    p.add_argument("files", nargs="+")
    a = p.parse_args()
    if a.profile == "calibrate":
        print(json.dumps(calibration(rows(a.files[0]))))
    elif a.profile == "series":
        result = series(rows(a.files[0]), json.loads(Path(a.files[1]).read_text()))
        print(json.dumps(result))
        if any(metric["review"] for metric in result.values()):
            raise SystemExit(1)
    else:
        base, candidate = [rows(f) for f in a.files]
        for x, y in zip(base[1:], candidate[1:], strict=True):
            for key in ["rep", "hash", "prompt_n", "predicted_n", "cache_n", "draft_n"]:
                assert x[key] == y[key], (x["rep"], key)
        print(
            json.dumps(
                {"baseline": measurements(base), "candidate": measurements(candidate)}
            )
        )
