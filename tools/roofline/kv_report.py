#!/usr/bin/env python3
"""Check run integrity, emit a shareable CSV and print within-pair differences."""

import argparse
import csv
import hashlib
import json
import re
import statistics
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))


def digest(obj):
    return hashlib.sha256(json.dumps(obj, sort_keys=True).encode()).hexdigest()


def max_swap(path):
    # Local watchdog samples include the trailing 10 s of system-wide swap-out.
    swap = path / "swap.tsv"
    if not swap.exists():
        return ""
    return round(
        max(int(line.split()[4]) for line in swap.read_text().splitlines()) / 2**20, 2
    )


def read(path, *, mode="endpoint"):
    d = json.loads((path / "client.json").read_text())
    log = (path / "server.log").read_text()
    run = (path / "run.log").read_text()
    trial = int(path.name.split("-")[-3])
    if not run.rstrip().endswith("status=0") or (path / "watchdog-stop.log").exists():
        raise ValueError(f"{path} failed the safety or completion checks")
    binary = re.search(r"^([a-f0-9]{64})  .*crimson-server$", run, re.MULTILINE)[1]
    if "sweep plan hot=90112 stage_slots=25178 mixer=true" not in log:
        raise ValueError(f"{path} missing stage plan")
    compare = d["arm"] in ("pinned280", "pinned440")
    if not compare:
        batch = 2048 if d["arm"] == "single" else 8192
        if (
            f"prefill chunk 2048, expert batch {batch}" not in log
            or "placed 911 tensors device=20155649024 bar=349634560 host=0" not in log
        ):
            raise ValueError(f"{path} changed placement or batch")
        if d["arm"] in ("plain", "pinned"):
            pin = str(d["arm"] == "pinned").lower()
            if (
                f"sweep begin pinned={pin} pages=280 hot=90112 total=499999" not in log
                or "sweep handoff positions=499999" not in log
            ):
                raise ValueError(f"{path} missing handoff")
        elif "sweep begin" in log:
            raise ValueError(f"{path} unexpected sweep")
        with (path / "sensors.csv").open() as f:
            if {r["power_dpm_force_performance_level"] for r in csv.DictReader(f)} != {
                "high"
            }:
                raise ValueError(f"{path} invalid clocks")
    samples = [s.split() for s in (path / "usage.tsv").read_text().splitlines()]
    vram = max(
        int(s[1]) for s in samples if d["start"] <= float(s[0]) * 1e9 <= d["end"]
    )

    def rows(name):
        for line in (path / name).read_text().splitlines():
            row = json.loads(line)
            if row["prompt_n"] == 500000:
                yield row

    rounds = list(rows("rounds.jsonl"))
    tokens = list(rows("tokens.jsonl"))[-1]["ids"]
    t = d["timings"]
    if t["cache_n"] or t["prefix_n"] or t["prompt_n"] != 500000 or t["load_ms"]:
        raise ValueError(f"{path} not a cold preloaded run")
    if t["resume"] != "reset" or t["ckpt_n"] != 245:
        raise ValueError(f"{path} unexpected checkpoint plan")
    if not tokens or len(rounds) < 3 or len(tokens) != t["predicted_n"]:
        raise ValueError(f"{path} missing answer or rounds")
    draft = [
        {k: v for k, v in r.items() if not k.endswith("_ms") and k != "t"}
        for r in rounds
    ]
    extra = {}
    if compare:
        from kv_pairs import page_info

        if hashlib.sha256(d["answer"].encode()).hexdigest() != d["answer_sha256"]:
            raise ValueError(f"{path} answer fingerprint mismatch")
        extra = page_info(path, d, log, run, samples, rounds, mode=mode)
        extra["fixed_config"] = digest((extra.pop("plan"), extra.pop("manifest")))
        extra["input_fingerprint"] = digest((d["request"], d["rendered"], d["ids"]))
        if path.name.split("-")[-2:] != [d["workload"], d["arm"]]:
            raise ValueError(f"{path} label mismatch")
        if (path / "binary.sha256").read_text().split()[0] != binary:
            raise ValueError(f"{path} wrong binary hash")
    return {
        **extra,
        "work": d["workload"],
        "pair": trial,
        "arm": d["arm"],
        "ttft_s": round(d["visible_ttft_ms"] / 1000, 6),
        "prefill_s": round(t["prompt_ms"] / 1000, 6),
        "peak_mib": round(vram / 2**20, 2),
        "cancel_ms": round(d["cancel_ms"], 2),
        "cancelled_at": d["partial"],
        "r1_ms": rounds[0]["round_ms"],
        "r2_ms": rounds[1]["round_ms"],
        "r3_ms": rounds[2]["round_ms"],
        "ckpt": t["ckpt_n"],
        "swap_10s_mib": max_swap(path),
        "tokens": len(tokens),
        "draft": t["draft_n"],
        "accepted": t["draft_n_accepted"],
        "correct": d.get("correct", ""),
        "input_sha": d["ids"],
        "answer_sha": d["answer_sha256"],
        "tokens_sha": digest(tokens),
        "rounds_sha": digest(draft),
        "server_sha": binary,
    }


def report(dirs, out, *, partial=False):
    rows = [read(p) for p in sorted(dirs)]
    if len({r["server_sha"] for r in rows}) != 1:
        raise ValueError("mixed builds")
    if any("effective" in r for r in rows):
        from kv_pairs import assess

        runs = [
            {
                "work": r["work"],
                "pair": r["pair"],
                "arm": int(r["arm"][6:]),
                "effective": r["effective"],
                "tokens": 500000,
                "prefill": 499999,
                "reuse": 0,
                "valid": True,
                "budget_ok": True,
                "ns": r["ns"],
                "prefill_ns": r["prefill_ns"],
                "build": r["server_sha"],
                "fixed_config": r["fixed_config"],
                "input": r["input_fingerprint"],
                "output": digest((r["tokens_sha"], r["answer_sha"], r["rounds_sha"])),
            }
            for r in rows
        ]
        result, success = assess(
            runs, count=10 if len(runs) > 20 else 5, ordered=True, partial=partial
        )
        print(
            json.dumps(
                {"workloads": result, "under60": success, "partial": partial},
                sort_keys=True,
            ),
            file=sys.stderr,
        )
    writer = csv.DictWriter(out, fieldnames=rows[0].keys(), lineterminator="\n")
    writer.writeheader()
    writer.writerows(rows)
    if "effective" in rows[0]:
        return
    for work in sorted({r["work"] for r in rows}):
        group = [r for r in rows if r["work"] == work]
        index = {(r["pair"], r["arm"]): r for r in group}
        if len(index) != len(group):
            raise ValueError(f"{work} duplicate runs")
        for key in ["input_sha", "answer_sha", "tokens_sha", "rounds_sha", "ckpt"]:
            if len({r[key] for r in group}) != 1:
                raise ValueError(f"{work} inconsistent {key}")
        for a, b in [
            ("x", "single"),
            ("plain", "x"),
            ("pinned", "x"),
            ("pinned", "plain"),
        ]:
            for key in ["ttft_s", "prefill_s"]:
                diffs = [
                    round(index[i, a][key] - index[i, b][key], 6)
                    for i in range(1, 6)
                    if (i, a) in index and (i, b) in index
                ]
                if diffs:
                    print(
                        work,
                        a,
                        "-",
                        b,
                        key,
                        diffs,
                        "median",
                        statistics.median(diffs),
                        file=sys.stderr,
                    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dirs", type=Path, nargs="+")
    report(parser.parse_args().dirs, sys.stdout)
