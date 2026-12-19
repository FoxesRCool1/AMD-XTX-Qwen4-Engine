"""Integrity checks and paired comparisons for the serial cold sweep."""

import csv
import itertools
import json
import re
from statistics import median

GOAL = 60_000_000_000
WORK = ("rf", "code")
ARMS = (280, 440)


def order(pair, work, reverse=False):
    return ARMS if (pair % 2 == 1) ^ (work == "code") ^ reverse else ARMS[::-1]


def mad(values):
    m = median(values)
    return median(abs(x - m) for x in values)


def stats(a, b):
    diffs = [y - x for x, y in zip(a, b, strict=True)]
    delta = median(diffs)
    return {
        "a": median(a),
        "b": median(b),
        "delta": delta,
        "pairs": diffs,
        "pct": median(-100 * d / x for d, x in zip(diffs, a, strict=True)),
        "mad": mad(diffs),
        "range": [min(diffs), max(diffs)],
        "threshold": max(mad(a), mad(b)),
        "wins": sum(d < 0 for d in diffs),
        "under": sum(y < GOAL for y in b),
        "below": median(b) < GOAL,
        "min": min(b),
        "max": max(b),
        "arm_mad": mad(b),
    }


def assess(rows, count=5, ordered=False, *, partial=False):
    """Partial reports require complete pairs in order and never decide a winner."""
    if partial and not ordered:
        raise ValueError("partial report requires acquisition order")
    index = {}
    signatures = {}
    if count not in (5, 10):
        raise ValueError("use five or ten pairs")
    for r in rows:
        work, pair, arm = r["work"], r["pair"], r["arm"]
        key = work, pair, arm
        if not (
            work in WORK
            and type(pair) is int
            and 1 <= pair <= count
            and arm in ARMS
            and r["effective"] == arm
            and key not in index
            and r["tokens"] == 500000
            and r["prefill"] == 499999
            and r["reuse"] == 0
            and r["budget_ok"] is True
            and r["valid"] is True
            and type(r["ns"]) is int
            and r["ns"] > 0
        ):
            raise ValueError(f"invalid or duplicate run {key}")
        sig = r["build"], r["fixed_config"], r["input"], r["output"]
        if not all(sig) or signatures.setdefault(work, sig) != sig:
            raise ValueError(f"fingerprint mismatch {key}")
        index[key] = r
    if (
        (not partial and len(index) != count * 4)
        or not index
        or len(index) % 2
        or len({v[:2] for v in signatures.values()}) != 1
    ):
        raise ValueError("missing runs or mismatched workload configuration")
    if ordered:
        expected = [
            (work, pair, arm)
            for pair in range(1, count + 1)
            for work in WORK
            for arm in order((pair - 1) % 5 + 1, work, pair > 5)
        ]
        if list(index) != (expected[: len(index)] if partial else expected):
            raise ValueError("wrong order or split pair")
    result = {}
    for work in WORK:
        size = sum(k[0] == work for k in index) // 2
        if not size:
            continue

        def measurement(field, work=work, size=size):
            return stats(
                *[
                    [index[work, i, arm][field] for i in range(1, size + 1)]
                    for arm in ARMS
                ]
            )

        s = measurement("ns")
        if ordered:
            s["prefill_ns"] = measurement("prefill_ns")
        s["favors_440"] = (
            None
            if partial
            else s["delta"] < -s["threshold"] and s["wins"] >= count * 4 // 5
        )
        result[work] = s
    return result, None if partial else all(s["below"] for s in result.values())


def check_budget(info, plan, actual, log):
    """Check the point-in-time admission calculations independently of sampling."""
    mib = 1 << 20
    fields = re.findall(
        r"^sweep budget total=(\d+) used=(\d+) free=(\d+) reserve=(\d+) uncertainty=(\d+) growth=(\d+) short=0$",
        log,
        re.MULTILINE,
    )
    if len(fields) != 1:
        raise ValueError("missing upload budget")
    total, used, free, reserve, guard, growth = map(int, fields[0])
    keep = max(1024, ((total - 1) // (2048 * mib) + 1) * 256) * mib
    if (
        total != info["total"]
        or not 0 < total
        or free > total - used
        or reserve != info["reserve"]
        or reserve < keep
        or guard != info["uncertainty"]
        or guard < 64 * mib
        or growth != info["growth"]
        or free < growth + reserve + guard
        or info["head"] != info["room"] - growth - reserve - guard
        or info["head"] <= 0
    ):
        raise ValueError("inconsistent physical reserve")
    for record in (plan, actual):
        snapshot = record["snapshot"]
        need = record["need"]
        if (
            snapshot["device"]["index"] == snapshot["bar"]["index"]
            or need["device"] - record["buffers"]["device_keep"] + need["bar"] != growth
            or need["ram"] > snapshot["ram"]
            or any(need[k] > snapshot[k]["free"] for k in ("device", "bar", "host"))
        ):
            raise ValueError("inconsistent physical device or host budget")
    return free - growth - reserve - guard


def page_info(path, d, log, run, samples, rounds, *, mode="endpoint"):
    pages = int(d["arm"].removeprefix("pinned"))
    t = d["timings"]
    info = json.loads((path / "budget.json").read_text())
    plan = json.loads((path / "plan.json").read_text())
    manifest = json.loads((path / "manifest.json").read_text())
    required = {
        "device",
        "driver",
        "shaders",
        "weights",
        "client",
        "revision",
        "policy",
        "mode",
    }
    if (
        pages not in ARMS
        or d["effective_pages"] != pages
        or d["prefill_positions"] != 499999
        or not required.issubset(manifest)
        or not all(manifest.values())
        or manifest["mode"] != mode
        or "server_exit=0" not in run
        or "released all tracked buffers" not in log
        or (path / "kernel.log").read_text().strip()
        or d["usage"]["prompt_tokens_details"]["cached_tokens"]
        or d["tokens"] != 500000
        or d["usage"]["prompt_tokens"] != 500000
        or t["resume"] != "reset"
        or d["stop"] not in ("stop", "length")
        or not d["answer"].strip()
        or t["load_ms"]
        or not d["handoff_ns"]
        or type(d["visible_ttft_ns"]) is not int
        or d["visible_ttft_ns"] <= 0
    ):
        raise ValueError(f"{path} invalid endpoint metadata")
    if (
        not plan["fits"]
        or plan["layers"] != list(range(d["host_layers"]))
        or plan["spec"] != 2
        or plan["hot"] != 90112
        or plan["ctx"] != 524288
        or plan["chunk"] != 2048
        or plan["batch"] != 8192
        or plan["seqs"] != 1
        or plan["kv"] != "q8"
        or not plan["mtp_weights"]
    ):
        raise ValueError(f"{path} incorrect placement")
    actual = json.loads(re.search(r"^engine: placement (.+)$", log, re.MULTILINE)[1])
    headroom = check_budget(info, plan, actual, log)
    fixed = {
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
    }
    if any(actual[k] != v for k, v in fixed.items()):
        raise ValueError(f"{path} plan changed during startup")
    plane = pages * 1114112
    layout = f"sweep layout requested_pages={pages} effective_pages={pages} pool_bytes={2 * plane} owner=1315983360 k=0..{plane} v={plane}..{2 * plane} indexer=980418560 ring=90112 copy=serial "
    if (
        log.count(layout) != 1
        or log.count(f"sweep begin pinned=true pages={pages} hot=90112 total=499999")
        != 2
        or log.count(f"sweep handoff positions=499999 ns={d['handoff_ns']}") != 1
        or f"sweep handoff positions={d['partial']} " not in log
    ):
        raise ValueError(f"{path} incorrect sweep")
    with (path / "sensors.csv").open() as f:
        sensors = list(csv.DictReader(f))
    times = [float(r[0]) * 1e9 for r in samples]
    if (
        len(times) < 2
        or times[0] > d["start"]
        or times[-1] < d["end"] - 1e9
        or any(not 0 < b - a <= 1e9 for a, b in itertools.pairwise(times))
        or not sensors
        or any(
            r["power_dpm_force_performance_level"] != manifest["policy"]
            or r["pci"] != manifest["pci"]
            for r in sensors
        )
        or any(
            int(r[8]) != info["total"] - int(r[1])
            or int(r[8]) < info["reserve"]
            or int(r[4]) < 4194304
            or int(r[7])
            for r in samples
        )
    ):
        raise ValueError(f"{path} incomplete or unsafe memory trace")
    swap = [line.split() for line in (path / "swap.tsv").read_text().splitlines()]
    if not swap or any(int(v[3]) >= 6 or int(v[4]) > 128 * 2**20 for v in swap):
        raise ValueError(f"{path} missing monitor or sustained swap")
    rest = rounds[3:]
    confirmed = t["predicted_n"] - sum(1 + r["accepted"] for r in rounds[:3])
    return {
        "effective": pages,
        "preflight_headroom_mib": info["head"] / 2**20,
        "upload_headroom_mib": headroom / 2**20,
        "checkpoint_ms": t["ckpt_ms"],
        "monitored_peak_mib": max(int(x[1]) for x in samples) / 2**20,
        "gtt_peak_mib": max(int(x[2]) for x in samples) / 2**20,
        "rss_peak_mib": max(int(x[3]) for x in samples) / 1024,
        "pss_peak_mib": max(int(x[6]) for x in samples) / 1024,
        "process_swap_peak_kib": max(int(x[7]) for x in samples),
        "disconnect_ns": d["cut_ns"],
        "ns": d["visible_ttft_ns"],
        "prefill_ns": round(t["prompt_ms"] * 1e6),
        "model_ms": t["ttft_ms"],
        "positions_s": 499999000 / t["prompt_ms"],
        "handoff_ns": d["handoff_ns"],
        "later_ms_per_token": sum(r["round_ms"] for r in rest) / confirmed
        if confirmed > 0
        else None,
        "min_free_mib": min(int(r[8]) for r in samples) / 2**20,
        "min_ram_mib": min(int(r[4]) for r in samples) / 1024,
        "load_s": float(re.search(r"model loaded in ([0-9.]+) s", log)[1]),
        "plan": fixed,
        "manifest": manifest,
    }
