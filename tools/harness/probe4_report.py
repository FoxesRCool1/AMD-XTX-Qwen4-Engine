"""Recompute the acceptance gate from the frozen schedule and private receipts."""

import argparse
import json
import re
from collections import defaultdict
from pathlib import Path

from probe4 import ARMS, SHARDS, TARGETS, digest, read_plan, require
from probe4_cases import ORDER, oracle, questions
from probe4_measure import NA
from probe4_render import render
from probe4_stats import compare_turns, rank
from probe4_validate import SCORE, TEXT, validate_group, validate_row, validate_worker


def evaluate(p, events):
    expected = {row["id"]: row for row in p["rows"]}
    planned = [(b, a) for b in (1, 2) for arms in ARMS.values() for a in arms]
    workers, refs, seen, releases = {}, {}, set(), set()
    errors = defaultdict(list)
    groups = defaultdict(list)
    reference_ids = set()
    truth = [{k: oracle(v) for k, v in questions(i, 29).items()} for i in range(12)]
    meta = None
    key = None
    hardware = False
    tickets = set()
    snapshots = set()
    resources = {}
    for num, event in enumerate(events, 1):
        where = "file"
        try:
            if isinstance(event, str):
                event = json.loads(event)
            kind = event["kind"]
            data = event["data"]
            if kind == "manifest":
                require(num == 1, "duplicate manifest")
                meta = data
                key = digest(meta)
                require(
                    meta["source"] in ("synthetic", "local-xtx")
                    and meta["plan"] == digest(p)
                    and meta["shards"] == SHARDS,
                    "manifest identity",
                )
                if meta["source"] == "local-xtx":
                    require(
                        re.fullmatch("[0-9a-f]{40}", meta["revision"])
                        and re.fullmatch("[0-9a-f]{64}", meta["diff"])
                        and all(
                            re.fullmatch("[0-9a-f]{64}", meta["files"][f])
                            for f in (
                                "tools/harness/probe4.py",
                                "tools/harness/probe4_worker.py",
                                "crates/engine/examples/probe4.rs",
                                "crates/engine/examples/probe4/group.rs",
                            )
                        ),
                        "missing hardware manifest",
                    )
                for build in ("base", "candidate"):
                    for binary in ("probe4", "crimson", "crimson-server"):
                        require(
                            re.fullmatch("[a-f0-9]{64}", meta["builds"][build][binary]),
                            "binary hash",
                        )
                require(
                    meta["builds"]["base"]["probe4"]
                    != meta["builds"]["candidate"]["probe4"],
                    "missing baseline",
                )
                hardware = meta["source"] == "local-xtx"
                continue
            b = event["block"]
            mode = event["mode"]
            where = data["id"] if kind == "group" else f"{b}/{mode}"
            require(
                b in (1, 2) and mode in ARMS and key and event["manifest"] == key,
                "binding",
            )
            # Reject NaN and infinity even on fields used only for diagnosis.
            json.dumps(data, allow_nan=False)
            if kind == "worker":
                require((b, mode) not in workers, "duplicate worker")
                validate_worker(data, p, mode)
                if workers:
                    first = workers[1, "base"]
                    require(
                        data["reference"] == first["reference"]
                        and data["driver"] == first["driver"]
                        and data["environment"]["kernel"]
                        == first["environment"]["kernel"],
                        "baseline drift",
                    )
                workers[b, mode] = data
                continue
            w = workers[b, mode]
            if kind in ("reference", "group") and mode == "shadow":
                for receipt in data["group"]["receipts"]:
                    ticket = (b, mode, receipt["epoch"], receipt["ticket"])
                    require(ticket not in tickets, "duplicate ticket")
                    tickets.add(ticket)
            require((b, mode) not in releases, "after release")
            if kind == "release":
                require(
                    data["mem_info_vram_used"] < 3 * 1024**3, "worker still resident"
                )
                resources[where] = {
                    "warm": w["warm"],
                    "anchor_ns": w["anchor_ns"],
                    "driver_after_exit": data["mem_info_vram_used"],
                }
                releases.add((b, mode))
                continue
            if kind == "reference":
                case, i = data["case"], data["repeat"]
                require(
                    mode == "shadow"
                    and 0 <= case < 12
                    and i in (0, 1)
                    and (b, case, i) not in reference_ids,
                    "reference ID",
                )
                require(data["follow"] == w["reference"], "reference isolation")
                g = data["group"]
                validate_group(g, "reference", w, ORDER[i], p["cases"][case])
                require(
                    refs.setdefault((b, case), g["scores"]) == g["scores"],
                    "unstable reference",
                )
                reference_ids.add((b, case, i))
                continue
            require(kind == "group", "unexpected record")
            where = data["id"]
            spec = expected[where]
            require(where not in seen, "duplicate")
            seen.add(where)
            require(
                all(data[k] == v and type(data[k]) is type(v) for k, v in spec.items())
                and spec["block"] == b
                and spec["mode"] == mode,
                "wrong assignment",
            )
            leases = validate_row(
                data, p, w, workers[b, "base"], refs.get((b, data["case"]))
            )
            if data["tool"] != NA:
                snapshots.add(data["tool"]["snapshot"])
            g = data["group"]
            if leases:
                data["replay"] = max(l["main"] - l["fork"] for l in leases)
                data["correct"] = sum(
                    x == truth[data["case"]][k] for k, x in g["answers"].items()
                )
            groups[b, spec["arm"]].append(data)
        except (
            ValueError,
            TypeError,
            KeyError,
            IndexError,
            AttributeError,
            OverflowError,
        ) as err:
            errors[str(where)].append(f"line {num} {err}")
    if not key:
        errors["file"].append("missing manifest")
    if len(snapshots) > 1:
        errors["file"].append("different test snapshots")
    for run_id in expected.keys() - seen:
        errors[run_id].append("missing")
    for b in (1, 2):
        for mode in ARMS:
            if (b, mode) not in releases:
                errors[f"{b}/{mode}"].append("missing release")
        for case in range(12):
            for i in range(2):
                if (b, case, i) not in reference_ids:
                    errors[f"{b}/shadow"].append(f"missing reference {case}/{i}")
    cells = {}
    for b, arm in planned:
        rows = groups[b, arm]
        name = f"{b}/{arm}"
        mode = next(m for m, a in ARMS.items() if arm in a)
        incomplete = (
            len(rows) != 105
            or "file" in errors
            or f"{b}/{mode}" in errors
            or any(k.startswith(name + "/") for k in errors)
        )
        measured = [r for r in rows if not r["warmup"]]
        warm = [r for r in rows if r["warmup"]]
        cell = {
            "groups": len(measured),
            "warmups": len(warm),
            "status": "open" if incomplete else "passed",
        }
        cells[name] = cell
        if not measured:
            continue

        def timing(field, baseline, rows=measured):
            return [round((r[field] - r[baseline]) / 1e6, 4) for r in rows]

        cell["turn_p50_ms"] = rank(timing("end_ns", "turn_start_ns"), 50)
        cell["to_main_p50_ms"] = rank(timing("next_main_ns", "turn_start_ns"), 50)
        if measured[0]["load"] == "check":
            cell["after_tool_p95_ms"] = rank(
                [(r["next_main_ns"] - r["tool"]["end_ns"]) / 1e6 for r in measured], 95
            )
        if arm not in (*TEXT, *SCORE):
            continue
        elapsed = [r["group"]["elapsed_ns"] for r in measured]
        cell.update({f"p{q}_ns": rank(elapsed, q) for q in (50, 95, 99)})
        cell.update(
            max_ns=max(elapsed),
            first_warmup_ns=warm[0]["group"]["elapsed_ns"] if warm else None,
            invalid_cutoffs=sum(
                row["finish"] == "length"
                for r in measured
                for rc in r["group"]["receipts"]
                for row in rc["rows"]
            ),
            peak_bytes=max(r["peak_extra_bytes"] for r in measured),
            max_replay=max(r["replay"] for r in measured),
            max_gap_ns=max(r["driver"]["gap_ns"] for r in measured),
            warmup_ns=[r["group"]["elapsed_ns"] for r in warm],
            correct=sum(r["correct"] for r in measured),
            invalid=sum(
                v is None for r in measured for v in r["group"]["answers"].values()
            ),
            restored=all(r["follow"] == workers[b, "base"]["reference"] for r in rows),
            timely=sum(
                r["group"]["elapsed_ns"] < p["deadline_ns"]
                and r["peak_extra_bytes"] < p["limit_bytes"]
                for r in measured
            ),
        )
        decisions = [r["group"]["verdict"] for r in measured if r["group"]["verdict"]]
        cell["behavior"] = {
            "valid": len(decisions),
            **{
                field: sum(d[field] for d in decisions)
                for field in ("flip", "stable", "order")
            },
        }
        cell["all_correct"] = sum(r["correct"] == 4 for r in measured)
        if arm in SCORE:
            # Positive means the first semantic candidate wins regardless of label.
            symmetric = {}
            for r in measured:
                a, b1 = r["group"]["scores"]["R"]
                c, d = r["group"]["scores"]["S"]
                symmetric[r["case"]] = ((a - b1) - (c - d)) / 2
            cell["symmetric_R_margin_per_case"] = symmetric
            cell["max_delta"] = max(r["delta"] for r in measured)
        if arm in TARGETS:
            receipts = [r["group"]["receipts"][0] for r in measured]
            leases = [rc["leases"][0] for rc in receipts]
            cell["post_release"] = receipts[-1]["after"]
            cell["max_rss_kib"] = max(r["rss_kib"] for r in measured)
            cell["max_driver_extra_bytes"] = max(
                max(
                    0,
                    workers[b, "shadow"]["warm"]["driver"]
                    - workers[b, "base"]["warm"]["driver"],
                )
                + r["driver"]["peak"]
                - r["driver"]["before"]
                for r in measured
            )
            cell["max_allocator_extra_bytes"] = max(
                max(
                    0,
                    workers[b, "shadow"]["warm"]["bytes"]
                    - workers[b, "base"]["warm"]["bytes"],
                )
                + rc["peak"]
                - rc["before"]["bytes"]
                for rc in receipts
            )
            cell["copied_bytes_max"] = max(l["copied"] for l in leases)
            cell["shared_tokens"] = sorted({l["split"] - l["main"] for l in leases})
            cell["p50_parts_ns"] = {
                **{
                    name: rank([l[name] for l in leases], 50)
                    for name in (
                        "reserve_ns",
                        "enter_ns",
                        "freeze_ns",
                        "common_ns",
                        "rewind_ns",
                        "release_ns",
                    )
                },
                **{
                    name: rank(
                        [sum(row[name] for row in rc["rows"]) for rc in receipts], 50
                    )
                    for name in ("prefill_ns", "head_ns")
                },
                "render_ns": rank([rc["render_ns"] for rc in receipts], 50),
            }
        if arm == "during":
            cell["min_release_slack_ns"] = min(
                r["tool"]["end_ns"] - r["group"]["release_ns"] for r in measured
            )
            cell["max_post_tool_block_ns"] = max(
                max(0, r["group"]["release_ns"] - r["tool"]["end_ns"]) for r in measured
            )
            cell["before_tool_end"] = sum(
                r["group"]["start_ns"] + r["group"]["elapsed_ns"] < r["tool"]["end_ns"]
                for r in measured
            )
        if arm in TARGETS and cell["timely"] != len(measured):
            cell["status"] = "missed"
        if arm in TEXT and cell["invalid"] and not incomplete:
            cell["status"] = "invalid text"
    source = "local-xtx" if hardware else "synthetic"
    status = (
        "missed"
        if any(c["status"] == "missed" for c in cells.values())
        else "open"
        if errors
        else "passed"
    )
    controls_valid = all(
        c["status"] == "passed" for k, c in cells.items() if k.split("/")[1] in TEXT
    )
    return {
        "resources": resources,
        "strict_status": "missed"
        if status == "missed"
        else "passed"
        if hardware and status == "passed" and controls_valid
        else "open",
        "scope": "private worker and controlled local check",
        "units": {
            "_ns": "nanoseconds",
            "_ms": "milliseconds",
            "_bytes": "bytes",
            "_kib": "KiB",
        },
        "limits": {
            "elapsed_ns_exclusive": p["deadline_ns"],
            "extra_bytes_exclusive": p["limit_bytes"],
        },
        "control_status": "passed" if controls_valid else "open",
        "source": source,
        "status": status,
        "cells": cells,
        "errors": dict(sorted(errors.items())),
        "comparisons": compare_turns(groups),
        "manifest": key,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("plan", "input", "out"):
        parser.add_argument("--" + key, type=Path, required=True)
    parser.add_argument("--strict", action="store_true")
    args = parser.parse_args()
    p = read_plan(args.plan)
    with args.input.open() as f:
        report = evaluate(p, f)
    render(report, args.out)
    print(
        report["source"],
        "score",
        report["status"],
        "text",
        report["control_status"],
        "strict",
        report["strict_status"],
        len(report["errors"]),
        "data issues",
    )
    if args.strict and report["strict_status"] != "passed":
        raise SystemExit(1)


if __name__ == "__main__":
    main()
