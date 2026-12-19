#!/usr/bin/env python3
"""Archive a 280 vs 440 campaign. Keep output including attempts private."""

import argparse
import contextlib
import csv
import io
import json
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import kv_report
from kv_ledger import write_ledger
from kv_screen import selection
from kv_screen import summary as screen_summary


def read_json(p):
    return json.loads(p.read_text())


def attempts(paths, accepted):
    for p in paths:
        run = (p / "run.log").read_text()
        match = re.search(r"^status=(\d+)$", run, re.MULTILINE)
        stop = p / "watchdog-stop.log"
        used = p in accepted
        kernel = p / "kernel.log"
        pair = int(p.name.split("-")[-3])
        if stop.exists():
            reason = stop.read_text().strip()
        elif kernel.exists() and kernel.read_text().strip():
            reason = "kernel log: " + kernel.read_text().strip()
        elif not match or match[1] != "0":
            reason = "no clean exit"
        elif not 1 <= pair <= 10:
            reason = "control or diagnostic"
        else:
            reason = "excluded pair"
        if used and reason != "excluded pair":
            raise ValueError(f"{p} excluded attempt in accepted list")
        row = {
            "run_id": p.name,
            "status": int(match[1]) if match else None,
            "included": used,
            "reason": None if used else reason,
        }
        if (p / "client.json").exists():
            d = read_json(p / "client.json")
            row.update(
                {
                    k: d[k]
                    for k in (
                        "arm",
                        "workload",
                        "visible_ttft_ns",
                        "prefill_positions",
                        "effective_pages",
                        "handoff_ns",
                        "answer_sha256",
                    )
                }
            )
            row["timings"] = d["timings"]
        if (p / "usage.tsv").exists():
            samples = [
                list(map(float, x.split()))
                for x in (p / "usage.tsv").read_text().splitlines()
            ]
            if samples:
                for k, idx in (
                    ("vram", 1),
                    ("gtt", 2),
                    ("rss_kib", 3),
                    ("pss_kib", 6),
                    ("swap_kib", 7),
                ):
                    row["max_" + k] = max(x[idx] for x in samples)
                row["min_free"] = min(x[8] for x in samples)
                row["min_ram_kib"] = min(x[4] for x in samples)
                row["swap_10s_mib"] = kv_report.max_swap(p)
        yield row


def write_json(path, d):
    path.write_text(json.dumps(d, sort_keys=True, indent=2, allow_nan=False) + "\n")


def campaign(paths, accepted, out, *, partial=False, operational=None):
    if not set(accepted).issubset(paths) or accepted != sorted(accepted):
        raise ValueError("missing accepted attempt")
    out.mkdir(exist_ok=True, parents=True)
    with (out / "attempts.jsonl").open("w") as log:
        for record in attempts(sorted(paths), accepted):
            print(json.dumps(record, sort_keys=True, allow_nan=False), file=log)
    summary = io.StringIO()
    with (
        contextlib.redirect_stderr(summary),
        (out / "pairs.csv").open("w", newline="") as f,
    ):
        kv_report.report(accepted, f, partial=partial)
    stats = json.loads(summary.getvalue())
    rows = list(csv.DictReader((out / "pairs.csv").read_text().splitlines()))
    first = accepted[0]
    manifest = read_json(first / "manifest.json")
    plan = read_json(first / "plan.json")
    manifest.update(
        {
            "binary": rows[0]["server_sha"],
            "config": rows[0]["fixed_config"],
            "reserved_bytes": read_json(first / "budget.json")["reserve"],
            "plan": {
                k: plan[k]
                for k in (
                    "layers",
                    "weights",
                    "buffers",
                    "spec",
                    "hot",
                    "ctx",
                    "chunk",
                    "batch",
                    "seqs",
                    "kv",
                )
            },
            "workloads": {
                r["work"]: {
                    "input": r["input_sha"],
                    "answer": r["answer_sha"],
                    "tokens": r["tokens_sha"],
                    "rounds": r["rounds_sha"],
                }
                for r in rows
            },
        }
    )
    manifest["run_ids"] = [p.name for p in accepted]
    manifest["partial"] = partial
    write_ledger(out / "sweep-ledger.csv")
    write_json(out / "manifest.json", manifest)
    write_json(out / "stats.json", stats)
    write_json(out / "blocks.json", screen_summary(rows))
    write_json(
        out / "selected-baseline.json",
        selection(manifest, rows, stats, operational=operational),
    )
    # This is the numerical screening step. Operational gates are separate.
    for work, d in stats["workloads"].items():
        print(work, d["wins"], d["delta"] / 1e9, d["threshold"] / 1e6, d["favors_440"])


if __name__ == "__main__":
    arg = argparse.ArgumentParser(description=__doc__)
    arg.add_argument("--out", required=True, type=Path)
    arg.add_argument("--accepted", type=Path, required=True)
    arg.add_argument("paths", type=Path, nargs="+")
    arg.add_argument("--partial", action="store_true")
    arg.add_argument("--operational", choices=("PASS", "REJECTED"))
    args = arg.parse_args()
    campaign(
        args.paths,
        [Path(x) for x in args.accepted.read_text().splitlines()],
        args.out,
        partial=args.partial,
        operational=args.operational,
    )
