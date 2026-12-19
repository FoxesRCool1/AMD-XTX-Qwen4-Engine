"""Plan the serial sweep, optionally reconciling its recorded copy commands."""

import csv
from pathlib import Path

from crimson_kv_sweep import LAYERS, PAGE, Q8_CELL, plan

POSITIONS = 499_999
BATCH = 8192
RING = 90_112
KINDS = ("history_h2d", "append_d2h", "ring_h2d")


def ledger(pages, n=POSITIONS, *, merge_tail=False, recorded=None):
    if (
        type(n) is not int
        or not 1 <= n <= 524288
        or type(pages) is not int
        or pages < 1
    ):
        raise ValueError("invalid shape")
    windows = plan(n, BATCH, pages, True)
    if merge_tail:
        if n != POSITIONS or recorded is not None:
            raise ValueError("merged tail is a byte-only model")
        windows.pop(-2)
    if recorded is not None and len(recorded) != len(windows):
        raise ValueError("missing or extra batches")
    rows = []
    p = old_h = 0
    for i, window in enumerate(windows):
        e, h = window.end, window.pinned_pages_per_layer
        depth = (e + PAGE - 1) // PAGE
        private = LAYERS * h
        occupied = private + depth - h
        if not (
            min(p, h * PAGE) <= old_h * PAGE
            and occupied == window.used_pages <= pages
            and 0 <= h <= depth
        ):
            raise ValueError(f"invalid residency at {p}")
        row = {
            "pages": pages,
            "start": p,
            "end": e,
            "positions": e - p,
            "chunks": (e - p + PAGE - 1) // PAGE,
            "depth_pages": depth,
            "private_pages_per_layer": h,
            "private_end_exclusive": private,
            "shared_start": private,
            "shared_end_exclusive": occupied,
            "shared_live_cells": max(0, e - h * PAGE),
            "history_start": min(h * PAGE, p),
            "history_end": p,
            "shrink": h < old_h,
        }
        expected = (
            max(0, p - h * PAGE) * LAYERS * Q8_CELL,
            (e - p) * LAYERS * Q8_CELL,
            min(n, RING) * LAYERS * Q8_CELL if e == n else 0,
        )
        if not merge_tail and expected[:2] != (
            window.history_h2d_bytes,
            window.append_d2h_bytes,
        ):
            raise ValueError(f"planner mismatch at {p}")
        if recorded is not None:
            r = recorded[i]
            if (r["pages"], r["start"], r["end"], r["h"]) != (pages, p, e, h):
                raise ValueError(f"wrong command span at {p}")
        for kind, b in zip(KINDS, expected, strict=True):
            actual = None if recorded is None else recorded[i][kind]
            if recorded is not None and (type(actual) is not int or actual < 0):
                raise ValueError(f"invalid {kind} bytes at {p}")
            row[kind + "_planned"] = b
            row[kind + "_recorded"] = actual
            row[kind + "_difference"] = None if actual is None else actual - b
        rows.append(row)
        p, old_h = e, h
    return rows


def write_ledger(path: Path, captures=None):
    rows = []
    for pages in (280, 440):
        rows.extend(ledger(pages, recorded=(captures or {}).get(pages)))
    with path.open("w", newline="") as f:
        writer = csv.DictWriter(f, fieldnames=rows[0], lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
    if any(v for r in rows for k, v in r.items() if k.endswith("_difference")):
        raise ValueError("copy region mismatch, see ledger")
