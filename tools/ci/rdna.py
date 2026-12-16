"""Model-free SPIR-V validation and offline RADV pipeline compilation."""

import argparse
import csv
import os
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/tune"))
import flight


def validate(out, validator):
    sources = sorted((ROOT / "kernels").glob("*.comp"))
    if not sources:
        raise RuntimeError("no shaders found")
    out.mkdir(parents=True)
    subprocess.run([validator, "--version"], check=True)
    for src in sources:
        spv = out / (src.stem + ".spv")
        subprocess.run(
            [
                "glslangValidator",
                "--target-env",
                "vulkan1.3",
                "-V",
                f"-I{src.parent / 'inc'}",
                src,
                "-o",
                spv,
            ],
            check=True,
        )
        subprocess.run(
            [validator, "--target-env", "vulkan1.3", "--scalar-block-layout", spv],
            check=True,
        )
    print(f"Validated {len(sources)} SPIR-V modules")


def shim_environment(tools, chip):
    # Mesa 26 removed RADV_FORCE_FAMILY. Never let a failed preload open a GPU.
    if sys.platform != "linux" or os.path.lexists("/dev/dri"):
        raise RuntimeError("use a CPU-only Linux guest without /dev/dri")
    lib = tools / "lib"
    icd = tools / "radv.json"
    shim = lib / "libamdgpu_noop_drm_shim.so"
    for path in (icd, shim, lib / "libvulkan_radeon.so"):
        if not path.is_file():
            raise FileNotFoundError(path)
    devices = subprocess.check_output(
        [tools / "amdgpu_list_devices"], text=True
    ).splitlines()
    if chip not in devices:
        raise RuntimeError(
            f"Mesa lacks {chip}. Available profiles: {', '.join(devices)}"
        )
    return {
        "LD_LIBRARY_PATH": str(lib),
        "VK_DRIVER_FILES": str(icd),
        "LD_PRELOAD": str(shim),
        "AMDGPU_GPU_ID": chip,
        "NODEVICE_SELECT": "1",
        "MESA_SHADER_CACHE_DISABLE": "true",
        "AMD_ENGINE_NO_WMMA": "0",
    }


def screen(out, tools, chip):
    env = shim_environment(tools, chip)
    binary = ROOT / "target/release/examples/shaderstats"
    link = out / "shaderstats"
    if not link.is_symlink():
        link.symlink_to(binary.resolve(strict=True))
    if link.resolve(strict=True) != binary.resolve(strict=True):
        raise RuntimeError("unexpected shaderstats binary")
    report = out / f"{chip}.tsv"
    flight.screen(out, report, family=chip, shim=env)
    flight.filters(report)  # Reject missing rows and failed reference shapes.
    with report.open() as f:
        rows = list(csv.DictReader(f, delimiter="\t"))
    rejected = [row for row in rows if row["status"] != "ok"]
    print(f"{chip}: {len(rows)} compiled, {len(rejected)} excluded by tuning rules")
    for row in rejected:
        print("  excluded", row["kernel"], row["wave"], row["spec"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--tools", type=Path, required=True, help="build-rdna.sh output"
    )
    parser.add_argument(
        "--out", type=Path, required=True, help="SPIR-V and TSV directory"
    )
    parser.add_argument(
        "--chip",
        choices=["navi31", "navi32", "navi33", "gfx1201"],
        help="screen previously validated shaders on this shim profile",
    )
    args = parser.parse_args()
    tools = args.tools.resolve()
    out = args.out.resolve()
    if args.chip:
        screen(out, tools, args.chip)
    else:
        validate(out, tools / "spirv-val")


if __name__ == "__main__":
    main()
