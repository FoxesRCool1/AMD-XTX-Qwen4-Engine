#!/usr/bin/env python3
"""Read the selected physical GPU's exposed sysfs sensors without changing settings."""

import argparse
import csv
import sys
import time
from pathlib import Path


def read(path):
    try:
        return path.read_text().strip()
    except OSError:
        return None


def sample(dev, hw):
    row = {"unix_ns": time.time_ns(), "mono_ns": time.monotonic_ns(), "pci": dev.name}
    for k in (
        "freq1_label",
        "freq1_input",
        "freq2_label",
        "freq2_input",
        "power1_average",
        "power1_cap",
        "temp1_label",
        "temp1_input",
        "temp2_label",
        "temp2_input",
        "temp3_label",
        "temp3_input",
        "fan1_input",
    ):
        row[k] = read(hw / k)
    for k in (
        "gpu_busy_percent",
        "mem_busy_percent",
        "mem_info_vram_used",
        "mem_info_gtt_used",
        "current_link_speed",
        "current_link_width",
        "power_dpm_force_performance_level",
    ):
        row[k] = read(dev / k)
    return row


def main():
    arg = argparse.ArgumentParser(description=__doc__)
    arg.add_argument(
        "--device", type=Path, required=True, help="DRM card device directory"
    )
    arg.add_argument("--pid", type=int, help="stop with the benchmark process")
    args = arg.parse_args()
    dev = args.device.resolve(strict=True)
    if read(dev / "vendor") != "0x1002" or read(dev / "device") != "0x744c":
        raise ValueError("select the actual Navi 31 device")
    (hw,) = [p for p in (dev / "hwmon").iterdir() if read(p / "name") == "amdgpu"]
    writer = None
    while args.pid is None or (Path("/proc") / str(args.pid)).exists():
        row = sample(dev, hw)
        if writer is None:
            writer = csv.DictWriter(sys.stdout, fieldnames=row)
            writer.writeheader()
        writer.writerow(row)
        sys.stdout.flush()
        if args.pid is None:
            break
        time.sleep(1)


if __name__ == "__main__":
    main()
