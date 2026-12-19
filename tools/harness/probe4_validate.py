"""Check raw worker receipts, memory, identity and timing."""

import math

from probe4 import TARGETS, require
from probe4_cases import verdict
from probe4_measure import NA

TEXT = ("serial", "text", "shared_text")
SCORE = ("single", "shared", "during", "after")


def uint(x):
    return type(x) is int and x >= 0


def memory(worker, base, receipts, driver):
    for r in receipts:
        for field in ("bytes", "buffers"):
            require(
                r["before"][field] == r["after"][field] == worker["warm"][field],
                "leaked allocation",
            )
        require(
            r["peak"] >= r["before"]["bytes"] + max(l["bytes"] for l in r["leases"]),
            "missed lease",
        )
    require(
        driver["samples"] > 2
        and driver["gap_ns"] > 0
        and driver["peak"] >= max(driver["before"], driver["after"]) > 0,
        "invalid memory trace",
    )
    largest = max(r["peak"] for r in receipts)
    return max(
        max(0, worker["warm"]["bytes"] - base["warm"]["bytes"])
        + largest
        - receipts[0]["before"]["bytes"],
        max(0, worker["warm"]["driver"] - base["warm"]["driver"])
        + driver["peak"]
        - driver["before"],
    )


def validate_group(g, arm, worker, order, hashes):
    require(g["hashes"] == hashes and len(set(hashes.values())) == 4, "variant hashes")
    start = g["start_ns"]
    end = start + g["elapsed_ns"]
    require(
        0 < start <= start + g["build_ns"] <= g["release_ns"] <= end,
        "release outside interval",
    )
    receipts = g["receipts"]
    require(len(receipts) == (4 if arm == "serial" else 1), "transport count")
    rows = []
    leases = []
    for receipt in receipts:
        require(
            receipt["epoch"] == worker["epoch"] and uint(receipt["ticket"]),
            "stale ticket",
        )
        require(
            receipt["labels"] == [32, 33]
            and receipt["suffix"] == [128] * len(receipt["rows"]),
            "label or suffix mismatch",
        )
        require(
            0 < receipt["render_ns"] <= receipt["worker_ns"] <= g["elapsed_ns"],
            "worker interval",
        )
        rows.extend(receipt["rows"])
        leases.extend(receipt["leases"])
    shared = arm in (*TARGETS, "after", "shared_text")
    require(len(rows) == 4 and len(leases) == (1 if shared else 4), "branch count")
    for l in leases:
        require(
            l["main"] == 131072
            and 0 <= 131072 - l["fork"] <= 64
            and 131072 <= l["split"] < 131200,
            "fork or split",
        )
        require(
            l["rewinds"] == (3 if shared else 0)
            and l["pages"] >= 2
            and l["bytes"] == 132427776 + 6488064 * l["pages"]
            and l["copied"] == l["bytes"] * (3 if shared else 1) + 66213888,
            "copy accounting",
        )
        require(
            all(
                uint(l[k + "_ns"])
                for k in ("reserve", "enter", "common", "freeze", "rewind", "release")
            ),
            "lease timing",
        )
    by_key = {}
    pairs = {}
    for k, row in zip(order, rows, strict=True):
        require(row["head_ns"] > 0 and row["prefill_ns"] > 0, "branch timing")
        if arm in TEXT:
            require(
                row["finish"] in ("stop", "length")
                and 0 < row["generated"] <= 8
                and (
                    row["answer"] is None
                    or (row["finish"] == "stop" and row["answer"] in ("A", "B"))
                ),
                "text cutoff",
            )
            by_key[k] = row["answer"]
        else:
            require(row["generated"] == 0 and row["finish"] == "score", "sampled score")
            a, b = row["scores"]
            require(
                all(
                    type(x) in (float, int) and math.isfinite(x) for x in (a, b, a - b)
                ),
                "bad logits",
            )
            pairs[k] = [a, b]
            by_key[k] = "A" if a > b else "B" if a < b else None
    require(
        g["answers"] == by_key
        and g["scores"] == pairs
        and g["verdict"] == verdict(by_key),
        "variant assignment",
    )
    return leases


def validate_row(r, p, w, base, ref):
    require(
        r["clock"] == "high" and r["follow"] == base["reference"] == w["reference"],
        "continuation or clock",
    )
    require(
        r["turn_start_ns"] < r["next_main_ns"] < r["end_ns"] and r["rss_kib"] > 0,
        "turn timing",
    )
    t = r["tool"]
    if r["load"] == "check":
        require(
            t["receipts"] == 1
            and t["valid"] is True
            and t["passed"] is True
            and t["exit"] == 0
            and t["delay_ms"] == 500
            and r["turn_start_ns"] <= t["start_ns"]
            and t["start_ns"] + 500000000
            <= t["continued_ns"]
            <= t["end_ns"]
            <= r["next_main_ns"]
            and t["duration_ms"] >= 500
            and t["snapshot"]
            and t["artifact"],
            "check evidence",
        )
    else:
        require(t == NA, "unexpected tool")
    g = r["group"]
    if r["mode"] != "shadow":
        require(g == r["peak_extra_bytes"] == r["delta"] == NA, "unexpected probe")
        return []
    leases = validate_group(g, r["arm"], w, r["order"], p["cases"][r["case"]])
    stop = g["start_ns"] + g["elapsed_ns"]
    require(
        r["turn_start_ns"] <= g["start_ns"] and stop <= r["next_main_ns"],
        "main resumed too soon",
    )
    if r["arm"] == "during":
        require(
            t["start_ns"] <= g["start_ns"] and stop < t["end_ns"], "missed check window"
        )
    if r["arm"] == "after":
        require(t["end_ns"] <= g["start_ns"], "expected after check")
    require(
        r["peak_extra_bytes"] == memory(w, base, g["receipts"], r["driver"]),
        "peak mismatch",
    )
    if r["arm"] in SCORE:
        require(ref == g["scores"] and r["delta"] == 0, "reference mismatch")
    else:
        require(r["delta"] == NA, "unexpected reference")
    return leases


def validate_worker(w, p, mode):
    for key in ("hot", "chunk", "mtp", "seqs", "format", "kv"):
        require(w[key] == p[key], "wrong " + key)
    for key in ("depth", "ctx"):
        require(w[key] == p["params"][key], "wrong " + key)
    require(
        p["device"] in w["device"]
        and w["environment"]["clock"] == "high"
        and w["environment"]["pci"] == "0000:03:00.0"
        and w["driver"]
        and w["environment"]["mem_info_vram_total"] > 25000000000,
        "wrong GPU",
    )
    require(
        w["shared"] is (mode == "shadow") and w["raw_pair"] is (mode == "shadow"),
        "capabilities",
    )
    require(
        w["reference"]["steps"] == 8
        and w["reference"]["cache"] == 131072
        and w["reference"]["hash"]
        and w["anchor_ns"] > 0
        and w["warm"]["driver"] > 0,
        "missing main reference",
    )
