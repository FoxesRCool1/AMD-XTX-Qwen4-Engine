# Contributing

The RX 7900 XTX is the performance target for Qwen4-35B-A3B. Reports from other RDNA3
cards are useful, especially when testing experimental host expert placement.

## Reporting a problem

Please include:

- the output of `amd-engine-server --list-devices` and `amd-engine info`,
- the commit from `amd-engine-server --version`, kernel and distribution,
- the GPU load line with the Vulkan driver, Mesa and build-time glslang versions,
- the command and the complete message; for a failed load, the VRAM in use before it
  (`cat /sys/class/drm/card*/device/mem_info_vram_used`),
- after a GPU reset or hang: the amdgpu lines of `journalctl -k`. Do not repeat the run to see whether
  it happens again; a reset closes the desktop session.

For a benchmark result, attach the `bench/results/endpoint-*.jsonl` the runner wrote: its first line
records the commit, the model files' hashes, the driver and the card's state.
Review the file before sharing. Check labels, workload names and metadata from other servers.
Older files can also include the hostname, full command line and local paths.

## Checking speculative decoding

For [issue #13](https://github.com/Maggus407/AMD-Engine/issues/13), the published fix
uses the same single-column pipeline for unrolled products at all window widths.
The cause on the reporting machine remains unconfirmed.

With both model shards installed and the full 24 GB card free of other models, run
`bash tools/check-spec.sh` from the checkout. Use `AMD_ENGINE_MODEL` and
`AMD_ENGINE_DEVICE` to select the first shard and card. The command checks matrix
products and expert routing, then compares 2,400 tokens of verification windows
against individual steps, including rejected drafts. Expect zero differences.
Report the first failing check and the environment above. Stop after a GPU reset.

## Changes

- [Offline Radeon checks](tools/ci/README.md) validate SPIR-V and compile the tuning grid
  on simulated Navi 31 and Navi 33 profiles. CI also reports experimental GFX1201 results.

- `./check.sh` must pass: file length (`tools/lint-lines.sh`), `cargo fmt`, clippy without warnings,
  and the tests that need no GPU.
  During edits, `./check.sh --quick` keeps the style and Clippy checks and filters out 11 slow
  CPU comparisons involving the model, projector or reference tokenizer. Run the default check
  with the relevant fixtures for parity coverage.
- A kernel change is not an improvement until its output matches the CPU reference
  (`crates/reference`) and, if it changes a number format, passes the logit gate
  (`cargo run -p engine --release --example q91b`). Both need the model and a free card; say in the
  pull request which tests you ran and on which card.
- Every risky change gets a switch and keeps the plain path.
- Future quants of this same model must select their kernels at load or command-recording time.
  Keep the existing XTX path and run the [regression check](bench/PROTOCOL.md#xtx-regression-check).
  Hold any change with a repeatable XTX slowdown. Include the CPU parity and logit results for
  each added format. Other models, GPU generations and vendors remain out of scope.
- Reuse of code: llama.cpp (MIT) with attribution in `THIRD-PARTY-NOTICES.md`; nothing from projects
  under a copyleft licence.
