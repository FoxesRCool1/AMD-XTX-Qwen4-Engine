"""Reduce auto-clock XTX controls using hash-matched RF05 compiler evidence."""

import argparse
import csv
import json
import sys
from pathlib import Path
from statistics import median

sys.path.insert(0, str(Path(__file__).resolve().parent))
import calibration
from kv_analysis import table
from kv_trace import require


def read_hashes(path):
    hashes = {}
    for line in path.read_text().splitlines():
        sha, name = line.split()
        require(calibration.digest(Path(name)) == sha, "changed binary or shader")
        hashes[Path(name).stem] = sha
    return hashes


def reduce(root, prior, baseline, out):
    old = {
        r["key"]: r
        for r in map(
            json.loads, (prior / "calibration/ceilings.jsonl").read_text().splitlines()
        )
    }
    meta = json.loads((baseline / "selected-baseline.json").read_text())
    isa = {}
    shaders = read_hashes(root / "shaders.sha256")
    binary = read_hashes(root / "binary.sha256")["rf_calibrate"]
    for line in (prior / "isa/calibration.jsonl").read_text().splitlines():
        e = json.loads(line)
        require(
            e["driver"] == meta["driver"].removeprefix("RADV "), "changed ISA driver"
        )
        isa[e["shader_sha256"], e["wave"], tuple(e["spec"])] = e
    rows = []
    checks = {}
    keys = (root / "groups.txt").read_text().splitlines()
    require(
        len(keys) == len(set(keys)) == 26
        and not (root / "kernel.log").read_text().strip(),
        "incomplete probes or kernel alert",
    )
    for key in keys:
        hist = old.get(key, old["dma_h2d"])
        require(
            hist["gpu_uuid"] == meta["device"]
            and hist["pci"] == meta["pci"]
            and hist["driver"] == meta["driver"].removeprefix("RADV "),
            "incompatible XTX",
        )
        path = root / "raw" / (key + ".log")
        row, samples = calibration.group(path, {}, shaders, isa)
        require(
            row["device_info"] == hist["device_info"]
            and row["valid"]
            and row["shader_sha256"] == hist["shader_sha256"],
            "incompatible shader or GPU",
        )
        match = key.replace("host_", "device_")
        if key.startswith("dispatch_"):
            match = key.rsplit("_", 1)[0]
        require(
            checks.setdefault(match, row["checksum"]) == row["checksum"],
            "paired checksum",
        )
        if key in old:
            require(row["checksum"] == hist["checksum"], "changed checksum")
        with path.with_suffix(".csv").open() as f:
            sensors = list(csv.DictReader(f))
        require(
            all(
                s["power_dpm_force_performance_level"] == "auto"
                and s["pci"] == meta["pci"]
                for s in sensors
            ),
            "wrong policy or device",
        )
        active = [
            s
            for s in sensors
            if any(
                r["unix_ns"] <= int(s["unix_ns"]) <= r["unix_ns"] + r["wall_ns"]
                for r in samples
            )
        ]
        require(active, "no in-sample telemetry")
        times = {
            k: median(int(s[k]) for s in active)
            for k in ("freq1_input", "freq2_input", "temp2_input", "power1_average")
        }
        links = sorted(
            {s["current_link_speed"] + " x" + s["current_link_width"] for s in active}
        )
        cols = (
            "key",
            "median",
            "unit",
            "mad",
            "min",
            "max",
            "n",
            "checksum",
            "warm_s",
            "valid",
            "shader_sha256",
            "raw_sha256",
            "wall_ns_per_run",
            "submit_ns_per_run",
            "wait_ns_per_run",
            "stamp_read_ns_per_run",
        )
        # Sanity bound without encoding/protocol overhead. A command span
        # can exclude completion on the host side of a posted write.
        wall = None
        warning = None
        if key.startswith(("kv_", "dma_", "host_")):
            wall = row["submission"]["read"] / row["wall_ns_per_run"]
            if links == ["16.0 GT/s PCIe x16"] and row["median"] > 32:
                warning = (
                    "command payload above raw link rate, exclude from PCIe ceilings"
                )
        if key == "fp16_matrix" and row["median"] > 123:
            warning = "above nominal reference, check measured clock and ISA"
        rows.append(
            {
                **{k: row[k] for k in cols},
                "gpu_uuid": meta["device"],
                "driver": meta["driver"],
                "policy": "auto",
                "binary": binary,
                "samples_active": len(active),
                **times,
                "link": " / ".join(links),
                "pci_numa_node": int((root / "pcie").read_text().splitlines()[0]),
                "wall_payload_gb_s": wall,
                "warning": warning,
                **{
                    k: row["submission"][k]
                    for k in ("flops", "read", "write", "dispatches", "barriers")
                },
                "runs_per_sample": samples[0]["runs"],
                "pcie_bytes": None,
                "external_vram_bytes": None,
                "prior_high": old[key]["median"] if key in old else None,
            }
        )
    table(out / "ceilings.csv", rows)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for k in ("root", "prior", "baseline", "out"):
        parser.add_argument("--" + k, type=Path, required=True)
    reduce(**vars(parser.parse_args()))
