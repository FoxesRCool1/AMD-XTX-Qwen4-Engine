#!/usr/bin/env python3
"""RF05. Reduce rf_calibrate groups under ROOT/calibration/raw to reproducible rates.

ROOT contains identity.json, shaders.json, and optionally isa/calibration.jsonl.
The calibration directory contains groups.txt (rf_calibrate --list), binary.sha256,
and raw/<group>.log (one checked process per group). ISA evidence is required
for the arithmetic ceilings. Raw GPU time is the sum of spans across submissions.
All rates count payload requests, excluding validation stores and auxiliary IDs.
The reproducible best is the third best observation (three supporting samples).
"""

import argparse
import csv
import hashlib
import json
import math
import re
import sys
from pathlib import Path
from statistics import median

sys.path.insert(0, str(Path(__file__).resolve().parent))
from calibration_work import arithmetic, describe, payload, require


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def records(path):
    result = {}
    for line in path.read_text().splitlines():
        tag, *items = line.split()
        record = {}
        for item in items:
            k, val = item.split("=", 1)
            require(k not in record, f"duplicate {k}")
            if k in {"key", "shader", "marker", "name", "checksum"}:
                record[k] = val
            elif k in {"gpu_ns", "warm_s", "period_ns"}:
                record[k] = float(val)
            else:
                record[k] = int(val)
            if isinstance(record[k], (int, float)):
                require(math.isfinite(record[k]) and record[k] >= 0, f"bad {k}")
        result.setdefault(tag, []).append(record)
    require(
        set(result) == {"device", "case", "warm", "sample", "pass", "heap"},
        "missing record",
    )
    return result


def rates(work, sample):
    """Return value and unit. Times and counts span all runs."""
    n = sample["runs"]
    gpu = sample["gpu_ns"]
    timed = work["marker"] != "none"
    require(
        n > 0 and work["phases"] in (1, 2) and n % work["phases"] == 0,
        "missing rotation",
    )
    require(work["marker"] in ("span", "each", "none"), "unknown timing mode")
    require((gpu > 0) == timed and gpu < n * 500_000_000, "bad GPU timestamp")
    require(sample["wall_ns"] > 0, "bad host interval")
    if work["key"].startswith("dispatch_"):
        time = gpu if timed else sample["wall_ns"]
        return time / (work["dispatches"] * n), "ns/dispatch"
    require(timed, "missing GPU interval")
    if work["flops"]:
        return work["flops"] * n / (gpu * 1000), "TFLOP/s"
    # DMA is host -> device. Count payload once, like a mapped host read.
    count = work["read"] + (
        0
        if work["key"] == "dma_h2d" or work["key"].startswith("kv_")
        else work["write"]
    )
    require(count > 0, "empty payload")
    return count * n / gpu, "GB/s"


def summarize(values, lower=False):
    require(len(values) >= 7, "need seven or more samples")
    middle = median(values)
    mad = median(abs(v - middle) for v in values)
    return {
        "n": len(values),
        "value": middle,
        "median": middle,
        "mad": mad,
        "spread": mad,
        "min": min(values),
        "max": max(values),
        "best_reproducible": sorted(values, reverse=not lower)[2],
    }


def group(path, identity, shaders, isa):
    key = path.stem
    parsed = records(path)
    (device,) = parsed["device"]
    (work,) = parsed["case"]
    (warm,) = parsed["warm"]
    (end,) = parsed["pass"]
    raw = parsed["sample"]
    require(work["key"] == end["key"] == key, "changed case")
    require(warm["warm_s"] >= 1 and warm["runs"] > 0, "insufficient warmup")
    require(
        end["checksum"] == warm["checksum"]
        and re.fullmatch("[0-9a-f]{16}", end["checksum"]),
        "invalid checksum",
    )
    require(
        1 <= device["valid_bits"] <= 64 and device["period_ns"] > 0, "no timestamps"
    )
    require(device["host_heap"] != device["device_heap"], "shared heaps")
    require(
        end["samples"] == len(raw) and len({r["runs"] for r in raw}) == 1,
        "bad sample count",
    )
    heaps = {v["name"]: v["peak"] for v in parsed["heap"]}
    require(
        len(parsed["heap"]) == 3 and set(heaps) == {"Device", "Bar", "Host"},
        "heap summary",
    )
    shader = work["shader"]
    spec = [work["spec"]] if shader in {"xp_rf_fma", "xp_rf_stream"} else []
    wave = None if shader == "vkCmdCopyBuffer" else 32
    shader_hash = shaders[shader] if wave else None
    evidence = isa.get((shader_hash, wave, tuple(spec)))
    valid = arithmetic(work, evidence)
    if key.startswith("dispatch_"):
        require(
            work["dispatches"] == 64
            and work["barriers"] == (0 if "independent" in key else 63),
            "bad dispatch sequence",
        )
    timed = work["marker"] != "none"
    common = dict(
        **identity,
        **describe(work),
        resource=key,
        key=key,
        valid=valid,
        source="empirical",
        method=f"gpu_{work['marker']}" if timed else "cpu_wall",
        time_source="vulkan_timestamps" if timed else "host_monotonic",
        measured_on_gpu=timed,
        device_info=device,
        submission=work,
        spec=spec,
        wave=wave,
        shader_sha256=shader_hash,
        raw_sha256=digest(path),
        external_vram_bytes=None,
        pcie_bytes=None,
        physical_bytes_source="unknown",
        logical_bytes_source="derived",
        payload_per_run=payload(work),
        checksum=end["checksum"],
        peak_bytes=heaps,
        warm_s=warm["warm_s"],
        warm_runs=warm["runs"],
    )
    samples = []
    for i, sample in enumerate(raw):
        require(sample["index"] == i, "missing or duplicate sample")
        require(
            i == 0 or raw[i - 1]["unix_ns"] < sample["unix_ns"],
            "nonmonotonic host clock",
        )
        value, unit = rates(work, sample)
        if not timed:
            sample["gpu_ns"] = None
        total = {
            f"total_{k}": work[k] * sample["runs"]
            for k in ("read", "write", "sink", "flops", "dispatches", "barriers")
        }
        samples.append(
            dict(
                **common,
                **sample,
                **total,
                value=value,
                unit=unit,
                scope="sample",
                wall_per_run_ns=sample["wall_ns"] / sample["runs"],
            )
        )
    stats = summarize([s["value"] for s in samples], lower=key.startswith("dispatch_"))
    clocks = {
        k + "_per_run": median(s[k] / s["runs"] for s in samples)
        for k in ["wall_ns", "submit_ns", "wait_ns", "stamp_read_ns"]
    }
    return dict(
        **common, **stats, **clocks, scope="group", unit=samples[0]["unit"]
    ), samples


def write_jsonl(path, rows):
    path.write_text(
        "".join(json.dumps(r, allow_nan=False, sort_keys=True) + "\n" for r in rows)
    )


def read_sensors(path, pci):
    """Process-level samples. These may include initialization and readbacks."""
    groups = {}
    if path.exists():
        with path.open() as f:
            for row in csv.DictReader(f):
                require(row["pci"] == pci, "sensor PCI mismatch")
                require(
                    row["power_dpm_force_performance_level"] == "high",
                    "clock policy changed",
                )
                if int(row["pid"]):
                    groups.setdefault(row["group"], []).append(row)
    return groups


def telemetry(rows):
    if not rows:
        return None
    data = {
        "n": len(rows),
        "scope": "process incl. warmup and verification",
        "clock_policy": "high",
    }
    for k in (
        "freq1_input",
        "freq2_input",
        "power1_average",
        "power1_cap",
        "temp1_input",
        "temp2_input",
        "temp3_input",
        "gpu_busy_percent",
        "mem_busy_percent",
        "mem_info_vram_used",
        "mem_info_gtt_used",
    ):
        values = [int(x[k]) for x in rows if x[k]]
        if values:
            data[k] = {"min": min(values), "max": max(values), "median": median(values)}
    for k in (
        "current_link_width",
        "current_link_speed",
        "freq1_label",
        "freq2_label",
        "temp1_label",
        "temp2_label",
        "temp3_label",
    ):
        data[k] = sorted({x[k] for x in rows if x[k]})
    return data


def reduce(root):
    out = root / "calibration"
    meta = json.loads((root / "identity.json").read_text())
    shader_file = root / "shaders.json"
    require(
        digest(shader_file) == meta["shader_manifest_sha256"], "shader manifest changed"
    )
    shaders = json.loads(shader_file.read_text())
    require(
        meta["device"] == "RX 7900 XTX" and not meta["dirty"], "unverified identity"
    )
    identity = {
        k: meta[k]
        for k in ("sha", "device", "gpu_uuid", "pci", "driver", "kernel", "cpu")
    }
    binary = (out / "binary.sha256").read_text().split()[0]
    require(re.fullmatch("[0-9a-f]{64}", binary), "bad binary digest")
    identity["binary_sha256"] = binary
    isa = {}
    source = root / "isa" / "calibration.jsonl"
    for line in source.read_text().splitlines() if source.exists() else []:
        evidence = json.loads(line)
        require(evidence["sha"] == meta["sha"], "mixed ISA revisions")
        isa[evidence["shader_sha256"], evidence["wave"], tuple(evidence["spec"])] = (
            evidence
        )
    keys = (out / "groups.txt").read_text().splitlines()
    require(len(set(keys)) == len(keys) == 46, "incomplete group list")
    sensors = read_sensors(out / "sensors.csv", meta["pci"])
    checks, ceilings, samples = {}, [], []
    for key in keys:
        require(re.fullmatch("[a-z0-9_]+", key), "invalid case")
        row, entries = group(out / "raw" / f"{key}.log", identity, shaders, isa)
        row["sensors"] = telemetry(sensors.get(key))
        if ceilings:
            require(row["device_info"] == ceilings[0]["device_info"], "changed device")
        match = key.replace("host_", "device_")
        if key.startswith("dispatch_"):
            match = key.rsplit("_", 1)[0]
        require(
            checks.setdefault(match, row["checksum"]) == row["checksum"],
            "paired output differs",
        )
        ceilings.append(row)
        samples.extend(entries)
        flag = "" if row["valid"] else " (unverified ISA)"
        print(
            f"{key:32} {row['median']:10.4f} ± MAD {row['mad']:.4f} {row['unit']}{flag}"
        )
    write_jsonl(out / "samples.jsonl", samples)
    write_jsonl(out / "ceilings.jsonl", ceilings)
    columns = [
        "key",
        "unit",
        "n",
        "median",
        "min",
        "max",
        "mad",
        "best_reproducible",
        "source",
        "valid",
    ]
    with (out / "ceilings.csv").open("w", newline="") as f:
        writer = csv.DictWriter(f, fieldnames=columns, extrasaction="ignore")
        writer.writeheader()
        writer.writerows(ceilings)


def self_test():
    """CPU-only fixtures, in memory. Never emit calibration observations."""
    base = {
        "key": "vram_copy",
        "read": 256 << 20,
        "write": 256 << 20,
        "footprint": 256 << 20,
        "marker": "span",
        "phases": 2,
        "flops": 0,
        "shader": "xp_rf_stream",
        "sink": 0,
    }
    obs = {"runs": 2, "gpu_ns": 2**20, "wall_ns": 2**21}
    require(rates(base, obs) == (1024, "GB/s"), "copy counts both directions")
    require(payload(base)["device_write_bytes"] == 256 << 20, "copy write count")
    dma = dict(
        base, key="dma_h2d", read=142606336, write=142606336, shader="vkCmdCopyBuffer"
    )
    require(rates(dma, obs) == (272, "GB/s"), "one-way host transfer")
    require(payload(dma)["host_read_bytes"] == dma["read"], "host transfer")
    dispatch = dict(base, key="dispatch_1_chain_none", dispatches=64, marker="none")
    require(rates(dispatch, dict(obs, gpu_ns=0)) == (16384, "ns/dispatch"), "host time")
    matrix = dict(
        base,
        key="fp16_matrix",
        shader="xp_rf_matrix",
        flops=137438953472,
        groups=2048,
        local=256,
        iters=256,
    )
    require(not arithmetic(matrix, None), "missing assembly")
    evidence = {"counts": {"store": 1}, "loops": [{"wmma_f16_f32": 4}]}
    require(arithmetic(matrix, evidence), "matrix operations per subgroup")
    require(rates(matrix, obs) == (262.144, "TFLOP/s"), "compute units")
    require(summarize(range(9))["best_reproducible"] == 6, "third highest")
    require(summarize(range(9), True)["best_reproducible"] == 2, "third lowest")
    for f in (
        lambda: rates(base, dict(obs, gpu_ns=0)),
        lambda: rates(base, dict(obs, runs=3)),
        lambda: payload(dict(base, write=0)),
        lambda: arithmetic(dict(matrix, flops=1), evidence),
        lambda: summarize(range(6)),
    ):
        try:
            f()
        except ValueError:
            continue
        raise AssertionError("invalid fixture was accepted")
    print("RF05 calibration CPU fixtures passed")


if __name__ == "__main__":
    arg = argparse.ArgumentParser(description=__doc__)
    arg.add_argument("root", type=Path, nargs="?")
    arg.add_argument("--self-test", action="store_true")
    args = arg.parse_args()
    if args.self_test:
        self_test()
    elif args.root:
        reduce(args.root)
    else:
        arg.error("specify the report root or --self-test")
