"""Generate shareable hardware metadata from an operator's local server log."""
import argparse
import hashlib
import json
from pathlib import Path
import platform
import subprocess


def command(*args):
    try:
        return subprocess.check_output(args, text=True, stderr=subprocess.DEVNULL).strip()
    except (OSError, subprocess.CalledProcessError):
        return None


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def dirty_hash():
    try:
        diff = subprocess.check_output(["git", "diff", "--binary", "HEAD"], stderr=subprocess.DEVNULL)
    except (OSError, subprocess.CalledProcessError):
        return None
    return hashlib.sha256(diff).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--shards", type=Path, nargs=2, metavar=("MODEL", "PLE"),
                        help="include SHA-256 of both installed shards without filenames")
    parser.add_argument("--link", required=True, help="physical path including adapter and port")
    parser.add_argument("--device", type=Path, help="the selected /sys/class/drm/cardN/device")
    parser.add_argument("--profile", required=True)
    args = parser.parse_args()
    fields = ("device", "vendor", "current_link_speed", "current_link_width", "max_link_speed",
              "max_link_width", "mem_info_vram_total", "mem_info_gtt_total")
    pci = {}
    if args.device:
        for field in fields:
            try:
                pci[field] = (args.device / field).read_text().strip()
            except OSError:
                pci[field] = None
    lines = args.log.read_text(encoding="utf-8", errors="replace").splitlines()
    hardware = [s for s in lines if s.startswith((
        "amd-engine: OS=", "amd-engine: AMD ", "matrix ", "heap ", "type ", "subgroup ",
        "Vulkan device=", "Device type=", "Host type=", "Bar type=", "engine: shared RAM ",
        "engine: model loaded in ", "engine: preload: Unavailable(\"shared RAM needs"))]
    if not any(s.startswith("Vulkan device=") for s in hardware):
        raise SystemExit("Missing hardware report. Start worker with AMD_ENGINE_GPU_REPORT=1")
    print(json.dumps(dict(profile=args.profile, link=args.link, pci=pci, binary_sha256=digest(args.binary),
                          shards_sha256=[digest(s) for s in args.shards or ()],
                          tracked_diff_sha256=dirty_hash(),
                          os=platform.system(), kernel=platform.release(), arch=platform.machine(),
                          git=command("git", "rev-parse", "HEAD"), compiler=command("rustc", "-Vv"),
                          hardware=hardware), indent=2))


if __name__ == "__main__":
    main()
