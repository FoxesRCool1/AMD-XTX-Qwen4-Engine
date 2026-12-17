# Resource checks

Use a fresh private HOME, TMPDIR, XDG data, cache and config roots and a
separate CARGO_TARGET_DIR. Set BIN to the absolute release directory.
Run the model-free checks with `python3 -B tools/integrity/fast.py` and
`cargo test --release --locked -p artifact -p server -p cli`.

## Separate profiles

Use Python 3.11+ with assertions enabled. On Linux first run
`cargo build --locked --release -p cli -p server` in the workspace.
For true offline checks, run `python3 -B tools/integrity/live.py matrix` on
a test card with strace, read-only weights and a matching BF16 projector.
The matrix alternates 65536 and 131072. Set `MATRIX_HIGH=98304` for a
smaller second context on a shared desktop. Linux read-only bind mounts
are accepted without changing the source permissions. Use
`python3 -B tools/integrity/live.py cancel-load` to interrupt an actual
preload after GPU allocations begin.
For the queue and streaming profile run `python3 -B tools/integrity/live.py races`.
Use the GPU script separately for startup, latency and long runs.
The [report](../../docs/resource-integrity-report.md) lists all commands
and the order of baseline calibration. Store stdout privately as JSON Lines.
Do not publish stderr, prompts or traces.

Run T10 on a Windows machine with an idle test card in a console with
Ctrl+Break support. Set TMP and TEMP to a private NTFS directory on the
same volume as a disposable local model pair, which must permit hard links
and deletion of those links. Set AMD_ENGINE_MODEL to the first shard and
AMD_ENGINE_DEVICE to the target device. Use a Vulkan-capable server build.

```powershell
cargo build --locked --release -p server
$env:SERVER = (Resolve-Path target/release/amd-engine-server.exe).Path
py -3 -B tools/integrity/windows.py
```

The test creates its own hard links in a new directory, obtains a real
answer and asks its own process group to stop. After a successful exit
it renames and unlinks the test entries and removes the private temp
directory immediately. An unsupported platform is blocked.

## GPU measurement rules fixed before the 100-cycle run

Check the idle device and its clocks using bench/PROTOCOL.md. Supply
AMD_ENGINE_DEVICE, AMD_ENGINE_MODEL, SERVER and CARD (the DRM device
directory). Run from the bundle with copy.txt. The test owns one process
group and a newly allocated loopback port per server. Never retry a reset.
Use the same settings for both builds, one slot, Q8, 131072 context,
1024-token chunks and six Rayon threads. Use CTX=65536 for a separate
small-context comparison. Run gpu.py base and bench separately. The first
request includes lazy load. Warm repetitions keep the process but reset the
prompt cache. Record TTFT excluding load, decode and output hash by seed.

Run gpu.py calibrate --count 8 on the baseline. Use the last six idle samples
to determine limits before running gpu.py long. At each successful unload,
wait one second then read /proc smaps_rollup RSS and private pages, open file
descriptors, DRM descriptors, task count, temp tree bytes and card-wide
VRAM. Require no DRM handles, unloaded health, a new load and the same valid
output each cycle. Card-wide use includes other applications. A closed
DRM device plus return to idle bounds is indirect evidence of GPU release.
Never add the filesystem cache to process private memory.

Mark cycles 1–10 warm-up. Compare medians of cycles 11–30 and 81–100
and inspect ten-cycle medians. Allow three times the calibration range,
with floors of 8 MiB for process memory and 32 MiB for device noise.
Allow no permanent growth in handles, threads or temp bytes beyond the
calibrated range. Flag a rise across all nine post-warm-up blocks for a repeat.
Report incomplete series separately. Use gpu.py starts for 100 independent
lazy startups. They exercise zero weight uploads. Loaded stops are separate.
