"""Summarize fresh 500K XTX runs from one build, after verifying the archived results."""

import argparse
import json
import math
import re
import statistics
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from kv_capture import probe
from xtx_context import verify_pilot
from xtx_profile import active_prefill
from xtx_guard import HOST_KEEP, MIB, RESERVE, require


def review_edits(directory):
    """Independently compare actual generated IDs, including the stop token."""

    def rows(name):
        return list(
            map(json.loads, (directory / (name + ".jsonl")).read_text().splitlines())
        )

    overflow, *records = rows("continuation")
    require(
        overflow["case"] == "overflow" and overflow["error"]["code"] == 400,
        "missing overflow rejection",
    )
    order = [
        "cold",
        "identical",
        "append",
        "early",
        "middle",
        "late",
        "early-cold",
        "middle-cold",
        "late-cold",
    ]
    require([r["case"] for r in records] == order, "missing or reordered case")
    seen = {}
    report = {}
    for row, tokens in zip(records, rows("tokens"), strict=True):
        name = row["case"]
        prefix = row["common"]
        t = row["timings"]
        n = row["tokens"]
        probe.check_counts(row, n, prefix > 0, prefix)
        require(
            n == tokens["prompt_n"]
            and len(tokens["ids"]) == t["predicted_n"]
            and t["cache_n"] <= t["prefix_n"] <= prefix
            and row["stop"] == "stop",
            "incomplete continuation",
        )
        seen[name] = (row["ids"], row["answer"], tokens["ids"])
        if name == "identical" or name.endswith("-cold"):
            reference = "cold" if name == "identical" else name.removesuffix("-cold")
            require(seen[reference] == seen[name], f"token mismatch for {name}")
        report[name] = {
            "input": n,
            "shared": prefix,
            "reused": t["cache_n"],
            "correct": row["correct"],
            "ttft_ms": row["visible_ttft_ns"] / 1e6,
        }
    require(
        (directory / "success.json").exists()
        and not (directory / "failure.json").exists(),
        "unclean continuation",
    )
    return report


def read(directory):
    def load(name):
        return json.loads((directory / f"{name}.json").read_text())

    def rows(name):
        with (directory / f"{name}.jsonl").open() as f:
            yield from map(json.loads, f)

    m = load("manifest")
    name = m["action"]
    require(
        name in ("rf", "code") and not (directory / "failure.json").exists(),
        "invalid attempt",
    )
    require(not (directory / "kernel.log").read_text().strip(), "kernel alert")
    verify_pilot(directory, name)
    log = (directory / "server.log").read_text()
    engine = load("models")["data"][0]["meta"]["engine"]
    require(
        engine["mtp_active"]
        and engine["offline"]
        and engine["capabilities"]["internal_positions"] == 0
        and "engine: prefill chunk 2048, expert batch 8192" in log
        and "sweep begin pinned=true pages=280 hot=90112 total=499999" in log
        and "sweep handoff positions=499999 ns=" in log
        and "released all tracked buffers" in log,
        "unexpected worker route",
    )
    success = load("success")
    cold, warm = load("client"), load("warm")
    t = cold["timings"]
    require(
        t["cache_n"] == t["prefix_n"] == 0
        and t["prompt_n"] == cold["tokens"] == 500000,
        "wrong cold input",
    )
    require(
        cold["prefill_positions"] == 499999 and cold["effective_pages"] == 280,
        "wrong handoff",
    )
    usage = list(rows("usage"))
    require(
        usage
        and all(
            r["pci"] == m["pci"]
            and r["power_dpm_force_performance_level"] == "auto"
            and not r["swap"]
            for r in usage
        ),
        "device or process swap",
    )
    require(
        usage[0]["unix_ns"] < cold["start"] < cold["end"] < usage[-1]["unix_ns"],
        "telemetry missing",
    )
    peak = max(int(r["mem_info_vram_used"]) for r in usage)
    available = min(r["available"] for r in usage)
    # Vulkan heap sizes can include inaccessible board memory. Use the
    # DRM total read by the allocator at load, as in the live stop check.
    match = re.search(
        r"^sweep budget total=(\d+) .* short=0$",
        (directory / "server.log").read_text(),
        re.MULTILINE,
    )
    require(match is not None, "missing board preflight")
    capacity = int(match[1])
    require(capacity - peak >= RESERVE and available >= HOST_KEEP, "reserve breached")
    return {
        "id": directory.name,
        "workload": name,
        "build": m["hashes"][m["command"][0]],
        "device": m["pci"],
        "host_layers": engine["host_expert_layers"],
        "xtx_prefill": active_prefill(engine, m["env"]),
        "answer": cold["answer_sha256"],
        "correct_ids": cold.get("correct"),
        "load_s": load("load")["seconds"],
        "wall_s": success["seconds"],
        "ttft_s": cold["visible_ttft_ns"] / 1e9,
        "prefill_s": t["prompt_ms"] / 1e3,
        "handoff_ms": cold["handoff_ns"] / 1e6,
        "elapsed_s": cold["elapsed_ms"] / 1e3,
        "cancel_ms": cold["cancel_ms"],
        "decode_tps": t["predicted_per_second"],
        "first_rounds_ms": [
            r["round_ms"] for r in rows("rounds") if r["prompt_n"] == 500000
        ][:3],
        "draft_n": t["draft_n"],
        "accepted": t["draft_n_accepted"],
        "warm_cache_n": warm["timings"]["cache_n"],
        "warm_ms": warm["visible_ttft_ms"],
        "peak_vram_mib": peak / MIB,
        "min_free_mib": (capacity - peak) / MIB,
        "min_available_mib": available / MIB,
        "swap_out_mib": success["swap_bytes"] / MIB,
    }


def stats(values):
    center = statistics.median(values)
    return {
        "median": center,
        "mad": statistics.median(abs(v - center) for v in values),
        "p95": sorted(values)[math.ceil(0.95 * len(values)) - 1],
        "max": max(values),
        "min": min(values),
    }


def report(paths, count):
    require(len({p.resolve() for p in paths}) == len(paths), "duplicate attempt")
    runs = [read(p) for p in paths]
    require(
        len(
            {
                (r["build"], r["device"], r["host_layers"], r["xtx_prefill"])
                for r in runs
            }
        )
        == 1,
        "mixed builds, devices or profiles",
    )
    summary = {}
    for work in ("rf", "code"):
        group = [r for r in runs if r["workload"] == work]
        require(len(group) == count and count > 0, f"expected {count} {work} runs")
        summary[work] = {
            key: stats([r[key] for r in group])
            for key in (
                "load_s",
                "ttft_s",
                "elapsed_s",
                "prefill_s",
                "cancel_ms",
                "peak_vram_mib",
                "min_free_mib",
                "min_available_mib",
            )
        }
    return {"runs": runs, "summary": summary}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--edits", type=Path)
    parser.add_argument("--count", type=int, default=10)
    parser.add_argument("paths", type=Path, nargs="+")
    args = parser.parse_args()
    result = report(args.paths, args.count)
    if args.edits:
        result["edits"] = review_edits(args.edits)
    print(json.dumps(result, indent=2, allow_nan=False))
