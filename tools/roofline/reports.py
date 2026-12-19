"""Aggregate additive quantities first. Report nested measurement scopes separately."""

import csv
import json
import math
from collections import Counter, defaultdict
from statistics import median

from trace_input import CONFIG, VARIANT, require, round_metadata
from work import BAND, METRICS, NOMINAL, above_compute, roof, seconds

CAL_KEYS = {"fp16": "fp16_matrix", "fp32": "fp32_independent"}
COUNTS = (
    "unique",
    "staged",
    "overflow",
    "requests",
    "fallback",
    "fallback_cells",
    "mixed_cells",
    "stage_bytes",
    "fallback_bytes",
    "logical_h2d_bytes",
)
SCRATCH = (
    "family_bytes",
    "attention_bytes",
    "score_bytes",
    "map_bytes",
    "slots",
)
HOST = ("flush", "tier", "flip", "rec", "submit", "wait", "wall")


def write_csv(path, rows):
    fields = dict.fromkeys(k for row in rows for k in row) or {"run_id": None}
    with path.open("w", newline="") as out:
        w = csv.DictWriter(out, fieldnames=list(fields), lineterminator="\n")
        w.writeheader()
        w.writerows(rows)


def ceilings(path, device, identity=None):
    rows, local = [], {}
    if "7900 XTX" in device:
        for key, value, unit in (
            ("fp16_matrix", 123, "TFLOP/s"),
            ("fp32_independent", 61.4, "TFLOP/s"),
            ("vram", 960, "GB/s"),
        ):
            rows.append(
                {
                    "device": device,
                    "resource": key,
                    "source": "nominal",
                    "method": "RF00 AMD",
                    "value": value,
                    "unit": unit,
                    "valid": True,
                }
            )
    measured = {}
    if path and path.is_file():
        for line in path.read_text().splitlines():
            if not line.strip():
                continue
            c = json.loads(line)
            key = c.get("resource", c.get("key"))
            require(
                c["device"] == device
                and key
                and key not in measured
                and not c.get("fixture"),
                "invalid calibration identity",
            )
            for k in ("sha", "gpu_uuid", "driver"):
                if identity and k in identity:
                    require(c.get(k) == identity[k], "calibration mismatch " + k)
            value = c.get("value", c.get("median"))
            valid = c.get("valid", True) is True and value is not None
            if valid:
                require(
                    math.isfinite(value) and value > 0, "invalid calibration median"
                )
            fields = ("unit", "n", "min", "max", "mad", "spread", "best_reproducible")
            row = {k: c.get(k) for k in fields}
            row.update(
                device=device,
                resource=key,
                value=value,
                valid=valid,
                source="calibration",
                method=c.get("method", "GPU median"),
            )
            rows.append(row)
            measured[key] = row
    copy = measured.get("vram_copy", {})
    for fmt, key in CAL_KEYS.items():
        p = measured.get(key, {})
        if p.get("valid") and copy.get("valid"):
            require(
                p["unit"] == "TFLOP/s" and copy["unit"] == "GB/s", "calibration units"
            )
            local[fmt] = (p["value"] * 1e12, copy["value"] * 1e9)
    return rows, local


def summary(items, spans, local):
    """One compatible variant in one depth band of one run."""
    s = items[0]
    duration_ns = sum(i["gpu_ns"] for i in items)
    t = seconds(duration_ns, "ns")
    share = t / seconds(spans, "ns")
    out = {
        k: s.get(k)
        for k in (
            *CONFIG,
            "variant",
            *VARIANT,
            "shader_sha256",
            "time_source",
            "evidence",
        )
    }
    out.update(
        events=len(items),
        dispatches=sum(i["dispatches"] for i in items),
        seconds=t,
        depth_gpu_share=share,
        barriers=sum(i["barriers"] for i in items),
    )
    for k in METRICS:
        values = [i[k] for i in items]
        out[k] = sum(values) if None not in values else None
        out[k + "_source"] = s[k + "_source"] if out[k] is not None else "unknown"
    for k in (
        "weight_bytes",
        "activation_bytes",
        "kv_bytes",
        "query_bytes",
        "key_bytes",
        "real_pairs",
        "padded_pairs",
        "routed_pairs",
        "items",
        "active_partials",
        "first_scan_equalities",
        "first_pass_atomics",
        "radix_bits",
    ):
        if k in s:
            out[k] = sum(i[k] for i in items)
    if out.get("padded_pairs"):
        out["occupancy"] = out["real_pairs"] / out["padded_pairs"]
    if out["elements"] is not None and t:
        out["elements_s"] = out["elements"] / t
    f, fmt = out["executed_flops"], s["format"]
    for boundary in ("logical", "modeled"):
        r, w = (out[f"{boundary}_{d}_bytes"] for d in ("read", "write"))
        if r is None or w is None or not t:
            continue
        out[boundary + "_gb_s"] = (r + w) / t / 1e9
        if not f or not r + w:
            continue
        out[boundary + "_flop_per_byte"] = f / (r + w)
        out["tflops"] = f / t / 1e12
        if out["memory"] == "device":
            for label, lines in (
                ("nominal", NOMINAL if "7900 XTX" in s["device"] else {}),
                ("local", local),
            ):
                if fmt not in lines:
                    continue
                proj = roof(f, r + w, t, *lines[fmt])
                for k in ("roof_tflops", "fraction", "ideal_s"):
                    out[f"{boundary}_{label}_{k}"] = proj[k]
    out["above_nominal_compute"] = above_compute(s["device"], fmt, f, duration_ns)
    out["events_above_nominal_compute"] = (
        sum(i.get("above_nominal_compute") is True for i in items) if f else None
    )
    fraction = out.get("logical_nominal_fraction")
    out["above_nominal_logical_roof"] = fraction > 1 if fraction is not None else None
    if out["above_nominal_compute"]:
        out["timing_warning"] = (
            "Above nominal compute. Check overlapping command intervals."
        )
    elif out["above_nominal_logical_roof"]:
        out["timing_warning"] = (
            "Above logical roof. Check cache reuse and interval attribution."
        )
    elif out["events_above_nominal_compute"]:
        out["timing_warning"] = "Some constituent intervals exceed nominal compute."
    return out


def interval_data(run, entries, end):
    """Half-open host intervals from chunk start to next chunk start. No splitting."""
    chunks = [e["chunk"][()] for e in entries]
    first, last = chunks[0], chunks[-1]
    wall = end - first["t"]
    total = sum(v["n"] for v in chunks)
    require(wall > 0, "invalid band interval")
    out = {k: run[k] for k in CONFIG}
    out.update(
        start_pos=first["pos"],
        end_pos=last["pos"] + last["n"],
        tokens=total,
        chunks=len(chunks),
        partials=sum(v["n"] != run["chunk"] for v in chunks),
        padded_tokens=sum(v["pad"] for v in chunks),
        form="+".join(dict.fromkeys(c["form"] for c in chunks)),
        stage_area=first.get("stage_area"),
        stage_slots=first.get("stage_slots"),
        interval_s=wall,
        interval_tps=total / wall,
    )
    out["ring_at"] = next((v["pos"] for v in chunks if v["form"] == "ring"), None)
    out["switches"] = ",".join(str(v["pos"]) for v in chunks if v.get("flip", 0) > 0)
    for k in HOST:
        if all(k in v for v in chunks):
            out["host_" + k + "_ms"] = sum(v[k] for v in chunks)
    if "host_wall_ms" in out:
        out["between_ms"] = 1000 * wall - out["host_wall_ms"]
    gathers = [g for e in entries for g in e["rf_gather"].values()]
    if gathers:
        out.update(
            gather_chunks=len(gathers),
            gather_us=sum(g["cpu_us"] for g in gathers),
            gather_bytes=sum(g["bytes"] for g in gathers),
        )
    stage = [v for e in entries for v in e["stage"].values()]
    if stage:
        out.update(
            stage_layers=len(stage),
            overflow_layers=sum(s["overflow"] > 0 for s in stage),
            max_unique=max(s["unique"] for s in stage),
        )
        out.update({k: sum(s[k] for s in stage) for k in COUNTS})
        slots = sum(s["slots"] for s in stage)
        out["slot_occupancy"] = out["staged"] / slots if slots else None
    rf = [v for e in entries for v in e["rf"].values()]
    if rf:
        out.update(round_metadata(run["sha"], rf[0]))
        for k in SCRATCH:
            vals = {v[k] for v in rf if k in v}
            if vals:
                out[k] = max(vals)
        for k in (
            "stamp_us",
            "bar_write_us",
            "ple_bytes",
            "dispatches",
            "barriers",
            "queries",
        ):
            if all(k in v for v in rf):
                out[k] = sum(v[k] for v in rf)
    return out


class Totals:
    def __init__(self, run):
        self.run = run
        self.ns = Counter()
        self.barriers = Counter()
        self.calls = Counter()
        self.events = Counter()
        self.spans = self.sample_tokens = self.sample_chunks = 0

    def add(self, sample):
        if sample["scope"] == "gpu_chunk":
            self.spans += sample["gpu_ns"]
            self.sample_tokens += sample["tokens"]
            self.sample_chunks += 1
        if sample["scope"] == "gpu_phase":
            for key in (
                ("gpu_phase", sample["family"]),
                ("gpu_family", sample["broad_family"]),
            ):
                self.events[key] += 1
                self.ns[key] += sample["gpu_ns"]
                self.calls[key] += sample.get("dispatches", 1)
                if "barriers" in sample:
                    self.barriers[key] += sample["barriers"]

    def update(self, info):
        info.update(gpu_chunks=self.sample_chunks, gpu_tokens=self.sample_tokens)
        if self.spans:
            phases = sum(v for (scope, _), v in self.ns.items() if scope == "gpu_phase")
            full = self.sample_tokens == info["tokens"]
            info.update(
                gpu_coverage="trace" if full else "sample",
                gpu_s=seconds(self.spans, "ns"),
                gpu_unassigned_s=(self.spans - phases) / 1e9,
            )
            for (scope, name), value in sorted(self.ns.items()):
                prefix = "family_" if scope == "gpu_family" else ""
                info[f"{prefix}{name}_ms"] = value / 1e6
        return info

    def ranking(self, interval, scope):
        rows = []
        ns = sorted(
            ((value, key) for key, value in self.ns.items() if key[0] == scope),
            key=lambda pair: (-pair[0], pair[1]),
        )
        for rank, (value, key) in enumerate(ns, 1):
            row = {k: self.run[k] for k in CONFIG}
            row.update(
                scope=scope,
                coverage=interval["gpu_coverage"],
                rank=rank,
                family=key[1],
                seconds=value / 1e9,
                gpu_share=value / self.spans,
                observations=self.events[key],
                dispatches=self.calls[key] if key in self.barriers else None,
                barriers=self.barriers.get(key),
                gpu_tokens=self.sample_tokens,
                gpu_s=self.spans / 1e9,
            )
            rows.append(row)
        return rows


def aggregate(run, events, emit, local, rows_for):
    bands, variants = [], []
    total = Totals(run)
    by_band = defaultdict(list)
    for pos, items in sorted(events.items()):
        by_band[pos // BAND].append(items)
    for entries in by_band.values():
        level = Totals(run)
        dispatches = defaultdict(list)
        for items in entries:
            for sample in rows_for(items):
                emit(sample)
                for dest in (level, total):
                    dest.add(sample)
                if sample["scope"] == "dispatch":
                    dispatches[sample["variant"]].append(sample)
        last = entries[-1]["chunk"][()]
        after = events.get(last["pos"] + last["n"])
        end = after["chunk"][()]["t"] if after else last["end"]
        bands.append(level.update(interval_data(run, entries, end)))
        variants.extend(summary(v, level.spans, local) for v in dispatches.values())
    if not bands:
        return {}, bands, variants, [], []
    all_items = [events[k] for k in sorted(events)]
    end = all_items[-1]["chunk"][()]["end"]
    interval = total.update(interval_data(run, all_items, end))
    return (
        interval,
        bands,
        variants,
        total.ranking(interval, "gpu_phase"),
        total.ranking(interval, "gpu_family"),
    )


def overhead(runs):
    """Matched-prompt medians. Keep controls and profiling times separate."""

    def key(r):
        return tuple(
            r[k]
            for k in (
                "device",
                "sha",
                "ctx",
                "hot",
                "batch",
                "chunk",
                "stage",
                "spec_depth",
                "prompt_sha256",
                "output_sha256",
            )
        )

    controls = defaultdict(list)
    for r in runs:
        if r["mode"] in ("production", "extended", "off"):
            controls[key(r)].append(r["prompt_ms"])
    for r in runs:
        control = controls[key(r)]
        if control:
            r["controls"] = len(control)
            r["control_ms"] = median(control)
            r["prompt_delta_pct"] = 100 * (r["prompt_ms"] / r["control_ms"] - 1)
