"""RADV ACO compiler statistics only. No command submission."""
import csv
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile


def variants():
    yield "gdn_delta_win", 32
    yield "xp_gdn_delta_win", 32, 128, 4
    yield "gdn_delta_win_fast", 32
    yield "xp_gdn_preload", 32, 128, 4
    yield "moe_route", 32
    yield "moe_route_fast", 32
    for wave in (32, 64):
        for k in ("mvr_iq4_xs", "mvr_q4_k"):
            yield k, wave, 1
    for c in range(1, 5):
        yield "mvd_q5_k", 32, c
        yield "mv_q6_k", 32, 32, 256, 0, c
        yield "mvd_q6_k", 32, c, 64
        yield "hc_down_q8_0", 32, 32, c, 4
        yield "hc_down_q8_0_fast", 32, 32, c, 4, 0
        yield "mvd_q8_0_gu", 32, c


def run(binary, tmp):
    env = dict(os.environ, RADV_FORCE_FAMILY="navi31", RADV_DEBUG="shaderstats,nocache")
    writer = csv.writer(sys.stdout, lineterminator="\n")
    keys = ["VGPRs", "SGPRs", "Subgroups per SIMD", "Spilled VGPRs", "Spilled SGPRs",
            "Scratch size", "LDS size", "Instructions", "VMEM"]
    writer.writerow(["shader", "wave", "spec", *keys])
    for kernel, wave, *spec in variants():
        spv = Path("target/rdna3-probes") / (kernel+".spv")
        src = Path("kernels") / (kernel+".comp")
        if src.exists():
            spv = tmp / (kernel+".spv")
            if not spv.exists():
                sp.run(["glslangValidator", "--target-env", "vulkan1.3", "-V", "-Ikernels/inc",
                        src, "-o", spv], stdout=sp.DEVNULL, check=True)
        s = sp.check_output([binary, spv, str(wave), *map(str,spec)], env=env,
                            text=True, stderr=sp.STDOUT)
        fields = dict(line.split(": ",1) for line in s.splitlines() if ": " in line)
        writer.writerow([kernel,wave," ".join(map(str,spec)), *(int(fields[k]) for k in keys)])


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(dir="target") as tmp:
        run(sys.argv[1], Path(tmp))
