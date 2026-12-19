"""Count only operations in the timed detail samples. Leave bus counters empty."""

import argparse
import csv
import json
import sys
from collections import Counter
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import work
from kv_analysis import table
from kv_trace import read_trace, require
from trace_rows import derive

KEYS = (
    "layer",
    "phase",
    "name",
    "role",
    "grid",
    "wave",
    "local",
    "spec",
    "shader",
    "mnk",
)
COUNTS = (
    "useful_flops",
    "executed_flops",
    "logical_read_bytes",
    "logical_write_bytes",
    "modeled_read_bytes",
    "modeled_write_bytes",
    "elements",
)


def operation(raw, b, hist, offsets):
    op = {**raw, "planes": int(raw["planes"]), "bytes": int(raw["bytes"])}
    name = op["name"]
    width = b["end"] - b["start"]
    if name in ("sweep_read", "sweep_pair"):
        op["name"] = "pf_attn_pair" if name == "sweep_pair" else "pf_attn_independent"
    if op["phase"] == "mtp" and op["layer"] != "-1":
        return work.count("unknown", "draft cache")
    # Score and attention rounds advance through the entire batch by layer.
    # GDN and the dense trunk projections are issued per inner chunk.
    entire = op["phase"] == "mtp" or name in (
        "sweep_read",
        "sweep_pair",
        "pf_attn_score",
    )
    n = width if entire else min(width, 2048)
    chunk = {"n": n, "pad": work.pad(n), "pos": b["start"], "ctx": 524288}
    if name == "moe_route" and width > 2048:
        return work.count("mixed", "chunk router", elements=n * 256)
    if name == "pf_hc_upmix" and op["phase"] == "mtp":
        return work.count("mixed", "draft mixer")
    result = derive(op, chunk, hist.get(int(op["layer"])), None, offsets)
    if name == "gemm_exp_q4_k" and width > 2048:
        # Two disjoint 1024-column slices. Each consumes all activation
        # columns, half the weights and half the output of the full product.
        require(raw["grid"].startswith("16,"), "unexpected down slice")
        for key in (
            "useful_flops",
            "executed_flops",
            "logical_write_bytes",
            "modeled_read_bytes",
            "modeled_write_bytes",
        ):
            result[key] //= 2
        result["logical_read_bytes"] -= result["weight_bytes"] // 2
        result["evidence"] += " (half-width slice)"
    if result["format"] == "transfer":
        result["executed_flops"] = result["useful_flops"] = None
    return result


def joined_gemm(events):
    """Report contiguous GEMMs between barriers as a second view, never additive."""
    runs = []
    for op, metrics in events:
        if not runs or int(op["i"]) == 0 or int(op["barriers"]):
            runs.append([])
        runs[-1].append((op, metrics))
    for group in runs:
        if len(group) < 2 or not all(
            o["name"] == "gemm_f16" and m["executed_flops"] for o, m in group
        ):
            continue
        first = group[0][0]
        ns = sum(int(o["gpu_ns"]) for o, _ in group)
        f = sum(m["executed_flops"] for _, m in group)
        yield {
            "layer": first["layer"],
            "roles": "+".join(o["role"] for o, _ in group),
            "executed_flops": f,
            "gpu_ns": ns,
            "joined_tflops": f / ns / 1000 if ns else None,
            "over_nominal": work.above_compute("RX 7900 XTX", "fp16", f, ns),
            "above_before": sum(
                bool(
                    work.above_compute(
                        "RX 7900 XTX", "fp16", m["executed_flops"], int(o["gpu_ns"])
                    )
                )
                for o, m in group
            ),
        }


def summarize(ops, b, joined):
    hist = {
        layer: work.histogram(total, real) for layer, (real, total) in b["hist"].items()
    }
    by_key = {}
    events = []
    offsets = Counter()
    for op in ops:
        metrics = operation(op, b, hist, offsets)
        events.append((op, metrics))
        key = tuple(op[k] for k in KEYS) + (metrics["format"], metrics["evidence"])
        if key not in by_key:
            by_key[key] = {
                **{k: op[k] for k in KEYS},
                "format": metrics["format"],
                "evidence": metrics["evidence"],
                "events": 0,
                "gpu_ns": 0,
                "barriers": 0,
                "dispatches": 0,
                **dict.fromkeys(COUNTS, 0),
            }
        row = by_key[key]
        row["events"] += 1
        for k in ("gpu_ns", "barriers", "dispatches"):
            row[k] += int(op[k])
        for k in COUNTS:
            v = metrics[k]
            row[k] = None if v is None or row[k] is None else row[k] + v
    require(sum(r["gpu_ns"] for r in by_key.values()) == b["gpu_ns"], "lost events")
    for layer in range(3, 40, 4):
        for kind in ("score", "sparse"):
            require(
                offsets[str(layer), kind] == work.pad(b["end"] - b["start"]),
                f"missing {kind} rounds",
            )
    joined.extend(joined_gemm(events))
    return list(by_key.values())


def view(data, label, joined=None):
    batches, _, _, ops = data
    rows = []
    experts = []
    for b in batches:
        if not b["hist"]:
            continue
        pos = b["start"]
        key = {**label, "start": pos, "end": b["end"]}
        for layer, (real, total) in b["hist"].items():
            experts.append(
                {
                    **key,
                    "layer": layer,
                    **work.histogram(total, real),
                    "empty": total.count(0),
                    "largest": max(total),
                    "small_1_to_16": sum(0 < v <= 16 for v in total),
                }
            )
        stream = [op for (p, g), events in ops.items() if p == pos for op in events]
        spans = []
        for r in summarize(stream, b, spans):
            memory = "device"
            if r["phase"] in ("history_h2d", "append_d2h", "diagnostic"):
                memory = r["phase"]
            elif 0 <= int(r["layer"]) < 8 and r["name"].startswith("gemm_exp"):
                memory = "mapped_weights"
            elif r["phase"] in ("mtp", "embed", "ple", "checkpoint") or r["name"] in (
                "copy",
                "fill",
            ):
                memory = "mixed"
            rows.append(
                {
                    **key,
                    **r,
                    "memory": memory,
                    "external_vram_read_bytes": None,
                    "external_vram_write_bytes": None,
                    "pcie_read_bytes": None,
                    "pcie_write_bytes": None,
                }
            )
        if joined is not None:
            joined.extend({**key, **span} for span in spans)
    return rows, experts


def project(row, limits):
    f, t = row["executed_flops"], row["gpu_ns"] * 1e-9
    read, write = row["logical_read_bytes"], row["logical_write_bytes"]
    fmt = row["format"]
    local = row["memory"] == "device"
    peak = limits.get(fmt)
    b = None if None in (read, write) else read + write
    model = work.roof(f, b, t, peak, limits["copy"]) if local else {}
    p = f / t if t and f else None
    nominal = work.above_compute("RX 7900 XTX", fmt, f, row["gpu_ns"])
    warning = None
    if p and peak and p > peak:
        warning = "unresolved above measured compute"
    if nominal:
        warning = "unresolved above nominal compute"
    if f and not t:
        warning = "unresolved zero interval"
    return {
        **row,
        "logical_flop_per_byte": model.get("flop_per_byte"),
        "tflops": p / 1e12 if p else None,
        "logical_gb_s": b / t / 1e9 if t and b else None,
        "logical_roof_tflops": model.get("roof_tflops"),
        "ideal_s": model.get("ideal_s"),
        "above_nominal": nominal,
        "warning": warning,
    }


def reduce(out, paths):
    from kv_plots import depth, roofline

    with (out / "ceilings.csv").open() as f:
        calibration = {r["key"]: r for r in csv.DictReader(f)}
    limits = {
        k: float(calibration[name]["median"]) * scale
        for k, name, scale in (
            ("copy", "vram_copy", 1e9),
            ("fp16", "fp16_matrix", 1e12),
            ("fp32", "fp32_independent", 1e12),
        )
    }
    with (out / "profiles.csv").open() as f:
        profiles = {r["run"]: r for r in csv.DictReader(f) if r["mode"] == "detail"}
    require(
        {p.name for p in paths} == set(profiles) and len(paths) == len(profiles),
        "detail selection mismatch",
    )
    rows = []
    experts = []
    joined = []
    for p in sorted(paths):
        r = profiles[p.name]
        meta = json.loads((p / "manifest.json").read_text())
        require(
            meta["device"] == calibration["fp16_matrix"]["gpu_uuid"]
            and meta["driver"] == calibration["fp16_matrix"]["driver"],
            "incompatible calibration",
        )
        data = read_trace((p / "server.log").read_text(), 499999, 280, "detail")
        kernels, hist = view(
            data, {"run": p.name, "work": r["work"], "device": meta["device"]}, joined
        )
        experts.extend(hist)
        rows.extend(project(k, limits) for k in kernels)
    table(out / "kernel-summary.csv", rows)
    table(out / "experts.csv", experts)
    table(out / "joined-gemm.csv", joined)
    for fmt in ("fp16", "fp32"):
        roofline(out / f"roofline-{fmt}.svg", rows, fmt, limits)
    depth(out)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("paths", type=Path, nargs="+")
    args = parser.parse_args()
    reduce(args.out, args.paths)
