# Setup and troubleshooting

[Quick start](../README.md#quick-start) · [Model files](#get-the-model) · [First run](#before-the-first-run) · [Troubleshooting](#if-it-does-not-start)

## Requirements

| Item | Requirement |
| --- | --- |
| GPU | Radeon RX 7900 XTX (24 GB). About 21.7 GiB of VRAM must be free at 131072 context, so the desktop on the same card may hold at most roughly 2.4 GiB |
| OS / driver | Linux with Mesa RADV. Developed on Arch Linux, kernel 7.3, Mesa 26.3.1. The driver must offer `VK_KHR_cooperative_matrix` |
| Host RAM | Developed with 62 GiB. The engine keeps an 11.5 GB lookup table in RAM, and the 20.5 GB weight file sits in the page cache |
| Build tools | Rust 1.99.1 through `rustup` (pinned in `rust-toolchain.toml`), the Vulkan loader, and `glslangValidator` from glslang 16.6 or newer (package `glslang`). Ubuntu 24.04 ships 15.1, which fails on one kernel: take the release from <https://github.com/KhronosGroup/glslang/releases> |
| Model | Both shards of `Qwen4-35B-A3B-UD-IQ4_XS`, 32 GB together (see "Get the model") |

The RX 7900 XTX is the main target. See the [second XTX hardware check](../research/2026-12-11-rdna3-review.md)
and [R9700 experiments](../research/2026-12-12-prefill-r9700.md). Use `--list-devices`
and `--device INDEX` to select a card explicitly on a multi-GPU system.

## Get the model

Use the [two downloads in the README](../README.md#download) or run this in the repository root.
The command pins the tested [Unsloth revision](https://huggingface.co/unsloth/Qwen4-35B-A3B-GGUF/tree/3260a77d6f04ad2a5b227b1915b6a1d148140fad/UD-IQ4_XS)
and resumes partial files.

```sh
mkdir -p models
repo=https://huggingface.co/unsloth/Qwen4-35B-A3B-GGUF
rev=3260a77d6f04ad2a5b227b1915b6a1d148140fad
for part in 00001 00002; do
  file="Qwen4-35B-A3B-UD-IQ4_XS-${part}-of-00002.gguf"
  curl -fL -C - -o "models/$file" "$repo/resolve/$rev/UD-IQ4_XS/$file" || break
done
sha256sum models/Qwen4-35B-A3B-UD-IQ4_XS-*.gguf
```

Compare both hashes with the table. The image projector is optional.

| File | Bytes | SHA-256 |
| --- | ---: | --- |
| `Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf` | 20,516,282,464 | `9ac1d6d207656af457571f7acd06896f0af1a71c40cd14ea1c99d2c1d2bd1832` |
| `Qwen4-35B-A3B-UD-IQ4_XS-00002-of-00002.gguf` | 11,520,258,240 | `419b93856e79a6f2338160d98d3b6b75042c57786af92c3010405b7b808dc4b4` |
| `Qwen4-35B-A3B-mmproj-BF16.gguf` (only for image input) | 902,822,144 | `db3ccef727493272bd338ca87a3e186caaf5fe442118de1c561f7e07ac15a70e` |

For vision, download the optional [BF16 projector](https://huggingface.co/unsloth/Qwen4-35B-A3B-GGUF/resolve/3260a77d6f04ad2a5b227b1915b6a1d148140fad/mmproj-BF16.gguf?download=true).
Save it as `models/Qwen4-35B-A3B-mmproj-BF16.gguf` and pass that path to `--mmproj`.

## Model selection

The server and CLI use `--model` first, then `AMD_ENGINE_MODEL`. Either can point to
the first shard or a directory. An explicit path limits the search to that location.

With neither set, the engine looks in `./models/`, the build checkout's `models/` directory (source builds only),
then `$XDG_DATA_HOME/amd-engine/`
(usually `~/.local/share/amd-engine/`). In `~/Downloads/` it checks only the original
filename listed above. To scan another folder, use `--model /path/to/folder`.

The portable bundles from `tools/pack-xtx.sh` omit all build-checkout fallbacks.
Use `AMD_ENGINE_WORKLOADS` or `./bench/workloads/` for named prompts. For
the sample prompts extracted beside the executables, set
`AMD_ENGINE_WORKLOADS="$PWD"` in that directory. The default benchmark output
is relative to the working directory. Git commit and dirty status in the
benchmark environment are unknown there. Record the bundle checksum and
`crimson --version` with the run.

Keep both shards together with the same prefix and the endings `-00001-of-00002.gguf`
and `-00002-of-00002.gguf`. The loader checks the architecture, dimensions and tensor
layout before selecting a profile. A folder with one compatible pair can also contain
other models. If two pairs match, choose one with `--model FILE`. If a model is present
but incomplete or incompatible, the engine reports the problem instead of silently
switching to another directory. Projectors and DFlash drafts alone do not select a model.

Only the Qwen4-35B-A3B Unsloth `UD-IQ4_XS` layout is supported. Run
`crimson server --print-config` to see the file and [resolved settings](server.md#automatic-defaults)
without opening the GPU.

The first shard includes the draft (MTP) block updated on 2026-12-07. A download from before (`513d029c…`) runs too, with fewer accepted drafts and
so a lower decode speed. `crimson info` identifies the revision.

### Offline operation and storage

With the files already present, run the following in the release directory.

```sh
./crimson --offline --model "$AMD_ENGINE_MODEL" doctor --json
./crimson server --offline --model "$AMD_ENGINE_MODEL" --print-config
./crimson server --offline --host 127.0.0.1 --port "$PORT" --seqs 1 --spec 0
```

The CLI and server print the selected path and source locally. Native agent
inference uses the same server startup. The HTTP model listing only publishes
the source label. The weights and table stay read-only and in place. Changing
context, draft depth or projector takes a restart. No startup download,
conversion or extraction is required. Keep mapped files stable until exit.
The host table is already on shard two. A replacement still requires the
complete original pair. GPU packing, shortlists and prefix caches live in
memory. The driver may maintain its own shader cache. Set
`MESA_SHADER_CACHE_DISABLE=true` to disable Mesa disk caching.

Neither program connects to another machine, with or without an option. They have no
provider, telemetry sender, update or download. `--offline` is stricter and means
two different things:

| Option | What it does | Inference |
| --- | --- | --- |
| `crimson server --offline` | Refuses to listen on anything but a numeric loopback address such as `127.0.0.1` or `::1`. `localhost` is refused because it needs a lookup | works |
| `crimson agent … --offline` | Answers [status questions](harness/README.md#local-control) from a saved session outside Git. No server request and no other program | refused |
| `crimson --offline doctor` and other model commands | Nothing changes, they use no network anyway | none |

For local work without the Internet start the server with `--offline` and leave the option
out for the agent. Clients of the server control their own tools and network. The flag is an
application policy, with no OS isolation guarantee for drivers or clients.

What happens without a command of yours:

| When | What |
| --- | --- |
| You run `crimson` in a terminal | It reuses the Crimson listener on 127.0.0.1:8090 or starts the adjacent `crimson-server` on loopback. A server it starts closes with the terminal |
| A session starts | The agent copies every accepted source file of the project into the session store, also files the model never reads |
| The terminal is open | It reads the Git branch every five seconds and, without a server, tries 127.0.0.1 every two seconds. With `--trust-project` it counts changed lines, which can run Git filters of the project |
| The model was used | It stays in VRAM until `/unload`, `/sleep`, `--idle-unload` or the end of the server |
| The GPU is opened | Mesa may write its shader cache below `~/.cache` |

Crimson installs no service, timer, autostart entry or updater.
[How this was checked](harness/h00-06/side-effects.md).

```sh
./crimson storage
./crimson cache list --json
./crimson cache clean --dry-run --json
./crimson cache clean --apply
```

On Linux these read the same inventory under `AMD_AGENT_HOME`
(default `~/.local/state/amd-engine`) and the selected local model.
`categories` sums files, bytes, disk blocks, protected and reclaimable blocks for history,
objects, attachments, caches, copies from before an upgrade and weights. Many small files
occupy far more blocks than bytes.
`doctor` additionally validates the layout. Check
`model_error` and `warnings` even on successful JSON
output. Schema 1 reports each filesystem identity once, with owner UID,
logical size, allocated bytes, use or skip reason, estimated reclaimable
blocks and removed bytes. Shared extents and filesystem accounting can change
actual free space. RAM and VRAM are null because no server is contacted.
Pass the original model and table selections to inspect non-default files.
This is a scoped inventory, so unrelated directories and driver caches stay
outside it. See [measurements](resource-integrity-report.md).

## Choosing the host n-gram table

The default UD-IQ4_XS pair includes an IQ4_NL per-layer embedding table (PLE).
Use `--ngram FILE` to replace only this table. The other 911 tensors, tokenizer,
MTP revision, GPU placement and cache settings still come from the selected model
and serving profile. All supported devices use the same host reader.

Keep both original shards. The loader verifies them before it accepts a replacement.
The replacement must be one GGUF file with exactly one `per_layer_token_embd.weight`
tensor of shape `[128, 160003584]`, in IQ4_NL, Q8_0, or BF16. An explicit path may end
in `.gguf_file`. A correctly packaged Q8_0 or BF16 second shard also works directly.
Q5_1 **tables** remain unsupported. The `--kv` option controls a separate cache.

Check the selection without using a GPU.

```sh
crimson --ngram /path/to/table.gguf quant-check
crimson --ngram /path/to/table.gguf info
crimson server --ngram /path/to/table.gguf --print-config
```

The flag takes precedence over `AMD_ENGINE_NGRAM`. An invalid winning path
is an error. Unset the variable and omit the flag to use the bundled table.
Tokenization, prompt rendering, vision projectors and draft models ignore the
variable. Restart the server to change tables.

**BF16 is experimental.** Its payload occupies 38.15 GiB of host memory when
resident, compared with 10.73 GiB for IQ4_NL. Allow additional room for the OS,
host experts and caches. This cost falls outside `--host-cache-budget`. A larger
table can cause paging, much longer warm-up and different answers. Choose a
trusted file for this exact model. Layout checks cannot verify its contents or
publisher. See [benchmark identity](benchmarks.md#n-gram-table-identity).

## Before the first run

**Save your work.** One test (`spec_equals_plain`) reset the card several times when run
alongside a desktop session. A reset closes your compositor and everything in it. Stop after a reset or ring timeout.

1. **Free the card.** Stop every other program that holds VRAM (other model servers, games). Check
   with `cat /sys/class/drm/card*/device/mem_info_vram_used`.
2. Optional for benchmarks. **Pin the GPU clocks** (as root; it returns to `auto` after a reboot). Find the
   7900 XTX's `cardN` first: on the development machine it is `card1`, and the scripts in `tools/`
   assume that.
   ```sh
   echo high | sudo tee /sys/class/drm/card1/device/power_dpm_force_performance_level
   ```
   Restore the previous performance level after benchmarking.
3. **Check the upload** on an otherwise free card. This compares a GPU hash of each weight with
   the file. For experimental placement, prefix the command with `TEST_HOST_EXPERT_LAYERS=12`
   or the layer count you plan to use.
   ```sh
   cargo test --release -p engine --test load -- --ignored --nocapture
   ```
4. Optional: let the server lock its lookup table in RAM (`ulimit -l unlimited`, or
   `LimitMEMLOCK=infinity` in a systemd unit). Without it the server prints "n-gram table not
   locked" and still works. The bundled table takes about 11 GB of RAM while the model is loaded.
   The server skips locking when Linux reports less than the mapped shard size plus 1 GiB available.
   A BF16 table needs about 38 GiB for the table alone.

   In a `systemctl --user` unit that line alone does nothing, because your user's own limit (often
   8 MB) caps it. Raise that too, then log in again:
   ```sh
   sudo mkdir -p /etc/systemd/system/user@$(id -u).service.d
   printf '[Service]\nLimitMEMLOCK=infinity\n' | sudo tee /etc/systemd/system/user@$(id -u).service.d/memlock.conf
   sudo systemctl daemon-reload
   ```

## If it does not start

| Message | Meaning |
| --- | --- |
| `model not found (tried …)` | none of the listed paths holds the first shard: `--model FILE` |
| `cannot open …-00002-of-00002.gguf` | Check the second shard's filename, byte count and hash against the download table. Keep it beside the first shard. |
| `not the Unsloth UD-IQ4_XS quantisation …` | another quant of the model; only UD-IQ4_XS runs |
| `architecture …, expected qwen4exp` / `unsupported model: …` | another model |
| `no RDNA3 Radeon card on the RADV driver … found …` | the card is not an RX 7000 on Mesa's RADV; the message lists what the Vulkan loader offers |
| `… has no VK_KHR_cooperative_matrix …` | the Mesa version is too old for the card |
| `cannot load: … need … GiB, only … GiB free` (HTTP 503 on the first request) | check which heap is short. For device memory, free VRAM or reduce context. For host memory, free RAM or reduce host expert layers |
| `glslangValidator not found` (while building) | install the `glslang` package |
| `shader compile failed: … extension not supported` (while building) | glslang is older than 16.6 |

## Checking another Qwen4 quant

Inference currently accepts only the Unsloth `UD-IQ4_XS` layout. Both known MTP revisions
use it. To inspect another trusted Qwen4-35B-A3B file without opening the GPU, run

```sh
cargo run --release --locked -p cli -- --model /path/to/first-shard.gguf quant-check
```

This checks the model configuration, tensor names, block types, shapes, shard placement and
format counts. A different layout exits with an error. A match does not establish weight
integrity or numerical parity. See the [XTX performance gate](../bench/PROTOCOL.md#xtx-regression-check)
for the requirements on future formats.

## Smaller RDNA3 cards

The RX 7900 XTX default keeps the main weights on the card. The experimental server flag
`--host-expert-layers N` puts the routed expert matrices of the first N trunk layers in
GPU-accessible host RAM. The GPU still computes the products. PCIe traffic can slow both
prefill and decode substantially. The default is zero host layers. To try automatic
placement, use [the experimental planner](rdna3-placement.md) with
`--auto-host-experts --print-plan`. Inspect the result before attempting an upload.

| Card | Example flags for testing | Weight VRAM | Additional host RAM |
| --- | --- | ---: | ---: |
| RX 7900 XTX | default | 19.10 GiB | 0 |
| RX 7900 XT | `--ctx 65536 --kv q8 --host-expert-layers 12` | 14.22 GiB | 4.88 GiB |
| RX 7800 XT | `--ctx 65536 --kv q8 --host-expert-layers 22` | 10.16 GiB | 8.94 GiB |

These figures come from the full weight placement plan with the draft block.
With `--spec 0` the server omits the draft weights. Leave room for the decoder, K/V cache,
desktop, host lookup table and staging buffers. Check the Vulkan host heap separately.
The server requires another 1.125 GiB of host budget for staging and reserve when placing
experts there. On a second XTX, 12 host layers passed upload verification and a short
generation check, with a large speed penalty. The XT cards have **no hardware validation
yet**. Check `--list-devices`
and use `--device INDEX` on multi-GPU systems.
See the [review and hardware checklist](../research/2026-12-11-rdna3-review.md) before testing.

## Setup prompt for a coding agent

Paste this into a coding agent (Claude Code, Qwen Code, …) started in an empty directory on the
machine with the card:

```text
Set up the Crimson inference engine from
https://github.com/Maggus407/Crimson on this machine and get one chat completion out
of it. Work step by step and stop at the first step that fails; explain what failed instead of
working around it.

Rules:
- This quick start assumes a 24 GB RX 7900 XTX running Mesa RADV on Linux. Stop if the hardware
  differs. Cards with less VRAM require a separate experimental setup.
- Never run sudo yourself. When a step needs root, show me the exact command and wait.
- Do not start any GPU workload while another program holds more than about 2.4 GiB of VRAM. Check
  /sys/class/drm/card*/device/mem_info_vram_used first and tell me what to close.
- The first GPU runs can reset the card and close my desktop session. Tell me to save my work
  before the first one, and wait for my go-ahead.
- Do not change power limits, clocks or voltages of the card, apart from the performance level in
  step 6. Do not modify system packages without asking.
- After any amdgpu reset or ring timeout in `journalctl -k`, stop. Do not repeat the run.

Steps:
1. Read README.md of the repository. Check the hardware and software: GPU model and its cardN
   under /sys/class/drm, kernel, Mesa version, that `vulkaninfo` lists VK_KHR_cooperative_matrix
   for the RADV device, free RAM, `glslangValidator`, `rustup`. Report what is missing and how to
   install it on this distribution.
2. Clone the repository and build: `cargo build --release -p server -p cli`.
3. Find the two model shards (Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf and
   -00002-of-00002.gguf; docs/setup.md section "Get the model"). If they are not on disk, ask me where I
   put them or whether to download them; do not download 32 GB without asking. Check their SHA-256
   against docs/setup.md. Set AMD_ENGINE_MODEL to the first shard unless it is in one of the places
   the engine looks in.
4. Run `target/release/crimson info` (no GPU) and show me the output.
5. The scripts in tools/ assume the card is card1. If it is a different cardN here, tell me, and
   use the right path in every command you run.
6. Ask me to pin the clocks:
   echo high | sudo tee /sys/class/drm/<cardN>/device/power_dpm_force_performance_level
7. After my go-ahead, check the upload:
   `cargo test --release -p engine --test load -- --ignored --nocapture`
   It must end with "mismatches []".
8. Start `target/release/crimson server --port 8090 --ctx 131072` in the background, wait for
   it to listen, send one chat completion with curl, and show me the answer and the `timings`
   block (tokens per second). Check `journalctl -k` for amdgpu messages afterwards.
9. Ask me to restore the previous clock setting. Report versions, load time, decode speed and
   any differences from the README.
```
