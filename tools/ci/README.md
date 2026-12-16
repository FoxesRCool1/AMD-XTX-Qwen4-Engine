# Offline Radeon compiler checks

The [CI workflow](../../.github/workflows/ci.yml) validates every compute
shader for Vulkan 1.3 and scalar block layout. It then uses the engine's
`shaderstats` example and [the tuning grid](../tune/flight.py) to compile
specialized wave32 and wave64 pipelines with Mesa RADV and ACO.

| Profile | CI policy |
|---|---|
| Navi 31 and Navi 33 | Require the selected chip, full compiler statistics for every variant and passing reference configurations. |
| GFX1201 | Collect experimental results. A failure is visible in the step log and does not block the build. |
| Navi 32 | Missing from Mesa 26.3.2's device table. Enable only after verifying a new profile with `amdgpu_list_devices`. |

Download `radv-compiler-statistics` from the workflow run for one TSV per
profile. A rejected tuning candidate can indicate register spills, scratch
use or more than 32 KiB of shared memory. The reference checks determine
whether these exclusions fail CI. Compare rows by chip, kernel, wave and
specialization on the same compiler versions.

The [AMDGPU shim](https://gitlab.freedesktop.org/mesa/mesa/-/blob/main/src/amd/drm-shim/README.md)
discards submissions. These jobs require no model or physical GPU. They
cannot verify output parity, memory admission, PCIe traffic or speed.
Follow the [hardware protocol](../../bench/PROTOCOL.md#xtx-regression-check)
for those checks.

## Reproduce the workflow

CI runs each chip check in a transient service with `PrivateDevices=yes`.
The compiler runs under the runner's user ID. This keeps virtual display
devices out of the compiler even when the host exposes `/dev/dri`.
Locally, the wrapper needs a user systemd instance. In an x86-64 Linux
guest without `/dev/dri`, you can replace `bash tools/ci/screen.sh` with
`python3 -B tools/ci/rdna.py` in the loop. The loader can open a real
GPU if preloading fails. [Mesa 26 removed the null-device switch](https://docs.mesa3d.org/relnotes/26.0.0.html)
that older scripts select with `RADV_FORCE_FAMILY`. This job also checks
the actual device name on each compiler invocation.

Install the build dependencies listed in CI, glslangValidator 16.6.0 and
the project Rust toolchain. From the repository root, use a fresh report
directory. The build downloads and checksums SPIRV-Tools 2026.4, its header
revision, libdrm 2.4.134 and Mesa 26.3.2. CI caches these tools separately
from the repository build.

```sh
set -e
bash tools/ci/build-rdna.sh target/rdna-tools
python3 -B -m unittest discover -s tools/ci
python3 -B tools/ci/rdna.py --tools target/rdna-tools --out target/rdna-report
cargo build --release --locked -p gpu --example shaderstats
for chip in navi31 navi33 gfx1201; do
    bash tools/ci/screen.sh --tools target/rdna-tools --out target/rdna-report --chip "$chip"
done
```
