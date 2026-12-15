# 00 — Context, local setup and performance targets

Written 2026-12-04 from measurements and file inspection on this machine. Everything here was
observed directly unless marked "estimate".

## Why this project exists

- Qwen4-35B-A3B (released 2026-12-04, GGUF arch `qwen4exp`) is the default local coding model.
- Strata (the fast engine used for Qwen3.8-Flash-Next) cannot load it: its kernels are compiled for
  one model shape, it does not know the fused tensors, the in-file MTP block or the `qwen4`
  tokenizer. A draft port exists upstream (PR #7790) but has never been run on an AMD GPU.
- llama.cpp master runs it today. It is the baseline to beat (numbers below).
- Goal: a single-purpose engine — one model, one GPU (RX 7900 XTX), this machine — with a Rust host.

## The model files (all in `~/Downloads`)

| File | Size | Content |
| --- | --- | --- |
| `Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf` | 20.5 GB | all weights, 911 tensors, MTP block included. Since 2026-12-07 the MTP block (`blk.40.*`, 0.594 GB) is Qwen's update of that day: SHA-256 `9ac1d6d2…bd1832`; the file as downloaded (`513d029c…`) is in `Qwen4-35B-A3B-mtp-20261204/`. Every number in this file was measured with the old block (`TODO.md` M1 has old against new). |
| `Qwen4-35B-A3B-UD-IQ4_XS-00002-of-00002.gguf` | 11.5 GB | one tensor: `per_layer_token_embd.weight` [128, 160003584] IQ4_NL (the n-gram "engram"/PLE table) |
| `Qwen4-35B-A3B-mmproj-BF16.gguf` | 0.9 GB | vision projector |

Header dumps: `gguf-header-shard1.txt`, `gguf-header-shard2.txt`, `gguf-header-mmproj.txt` (made with
`../tools/ggufdump.py`, header-only, never reads weights).

Key hyperparameters: 41 blocks = 40 trunk + 1 MTP block (`blk.40`, `nextn.*`); n_embd 2048;
16 heads / 2 KV heads, key length 256; layers 3,7,…,39 full attention with sparse indexer
(4 heads × 128, top-k 2048, compress ratio 4), the other 30 are gated-delta-net recurrent layers
(state 128, 16 groups, rank 32, inner 4096, conv kernel 4); MoE 256 experts, top-8, FF 512, plus a
shared expert; hyper-connections count 4, low rank 256; vocab 248320; trained context 1,048,576.

Fused tensors that differ from Qwen3.8-Flash-Next's GGUF layout:
`attn_qkv_gate` [2048, 12288] (= qkv 8192 + gate 4096), `ssm_beta_alpha` [2048, 64] (= 32 + 32),
`hc_{attn,ffn}_down_inject` [8192, 260] (= down 256 + inject 4).

## Weight bytes by role (from `../tools/active.py`)

| Role | Size | Params | Bits/weight | Read per decoded token |
| --- | --- | --- | --- | --- |
| Trunk dense (attention, GDN, hyper-connections, shared experts, routers) | 1.650 GB | 1.783 B | 7.40 | all |
| PLE dense (layer 1 key/value/conv) | 0.042 GB | 0.021 B | 16 | all |
| Routed experts, 40 layers × 256 | 17.448 GB | 32.212 B | 4.33 | 8/256 = 0.545 GB |
| Output head `output.weight` | 0.417 GB | 0.509 B | 6.56 | all |
| Token embedding | 0.350 GB | 0.509 B | 5.50 | one row |
| MTP block dense | 0.040 GB | 0.053 B | 6.04 | per draft |
| MTP block experts | 0.554 GB | 0.805 B | 5.50 | 8/256 per draft |

- Weights read per decoded token: **2.66 GB** (1.70 dense + 0.42 head + 0.55 experts).
- One MTP draft step: 0.058 GB plus the output head (0.42 GB) unless a vocabulary shortlist is used.
- Active parameters per token: 3.32 B → about 6.6 GFLOP. Compute is not the limit.

## Ceiling (computed, not measured)

- Card memory bandwidth: 384-bit × 20 Gbps GDDR6 = 960 GB/s (spec).
- No speculation: 960 / 2.66 ≈ **361 tok/s** at 100 % bandwidth and zero overhead.
- Depth-2 speculation: one verify round reads dense + head once and experts 3× ≈ 3.87 GB → 248
  rounds/s; at 1.78 tokens/round (Strata PR measurement on RTX 4090) ≈ **440 tok/s**; at perfect
  acceptance ≈ 740 tok/s.
- Real engines use 25–37 % of the bandwidth bound (quant decode cost + per-kernel overhead).
- RTX 4090 (1008 GB/s, almost the same bandwidth) with the Strata draft port: 103 tok/s without
  MTP, 224 tok/s with `--spec 2` (UD-Q4_K_XL). That is the "known reachable" mark for a tuned engine.

## Baseline to beat — llama.cpp on THIS machine (measured 2026-12-04 by another session)

Route `qwen4-35b` in `~/.config/llm/llama-swap.yaml`, binary `~/llama.cpp-qwen4/build/bin/llama-server`
(git worktree of `~/llama.cpp`, detached at origin/master a4e5552db, build 12980, Vulkan-only).
Sweep results: `~/Tiel/results-qwen4-20261204-13*.tsv`, rows in `~/Tiel/sweeps/QWEN4-*.rows`.

| Config | Decode tok/s (copy / long 20K / reason) | Prefill tok/s |
| --- | --- | --- |
| Deployed route: Vulkan, 131072 ctx, q8_0 KV, MTP depth 2, ub 512 | **136 / 143 / 147** (131 at 80K depth) | ~2200 |
| All experts on GPU, 65536 ctx | 136 / 142 / 142 | ~2600 |
| A few layers' experts in host RAM behind the GPU cache | 99 / 99 / 97 | ~1600 |
| Spill into GTT | 70–74 | ~430 |

Other findings recorded in that config: MTP depth 2 is best (depth 1: 125–134 at 80 % acceptance,
depth 3: 122–131 at 43 %); buffers at 131072: weights 19.2 GiB, KV q8_0 1.36 GiB + indexer keys
0.34 GiB, compute 0.35 GiB; `--spec-type none` crashes that build.

**Targets for the new engine** (same prompts, same context, same quality):

| Milestone | Decode | Prefill |
| --- | --- | --- |
| Parity (engine is correct and not slower) | ≥ 140 tok/s | ≥ 2200 tok/s |
| First win | ≥ 200 tok/s | ≥ 3500 tok/s |
| Stretch (RTX 4090 Strata parity and beyond) | ≥ 250 tok/s | ≥ 6000 tok/s |
| Physical bound at measured acceptance | ~440 tok/s | — |

## Local machine

| Item | Value |
| --- | --- |
| GPU | AMD Radeon RX 7900 XTX, `gfx1100`, 96 compute units, wavefront 32, max workgroup 1024, 24.57 GB VRAM visible |
| CPU | Ryzen 9 7950X, 16 cores / 32 threads; AVX2, AVX-512 (F, BW, DQ, VL, VNNI, BF16, VBMI, VBMI2, IFMA), F16C, FMA |
| RAM | 62 GiB; transparent huge pages `always`; no explicit huge pages; `ulimit -l` = 8192 kB (raise `LimitMEMLOCK` for pinned memory) |
| OS | Arch Linux, kernel 7.3.4-arch1-2, a Wayland desktop that composites on the same GPU |
| Disk | `/home` 847 GB free; root partition is small (49 GB) — keep everything under `/home` |
| ROCm | 10.1.0 in `/opt/rocm` (hip-runtime-amd 10.1, HIP 7.16, rocBLAS 10.1, hipBLAS 10.1, rocWMMA 10.1, rocm-llvm 10.1 with `amdclang++`, rocprofiler-register, roctracer) |
| Vulkan | RADV, Mesa 26.2.7, API 1.4.354; glslang 16.6, shaderc/glslc 2026.4, SPIRV-Tools 2026.4; `slangc` not installed |
| Rust | rustc / cargo 1.99.1, rustup 1.29.1 |
| C/C++ | clang 23.1.5, cmake 4.5.0, ninja 1.13.2 |

## Local reference code

| Path | What | Rule |
| --- | --- | --- |
| `~/llama.cpp-qwen4` | llama.cpp master worktree with Qwen4 support; the correctness reference and baseline | read; build tools for logit dumps; do not break the running route |
| `~/llama.cpp` | same repo, branch `inkling-dspark` (used by the `inkling-mini` route) | do not switch branches |
| `~/strata-Qwen/repo` | Strata, working tree from 2026-10-06 (production for Flash-Next); upstream at `origin/main` (v0.2.25) | read via `git show origin/main:<path>`; never modify the working tree |
| `~/Tiel` | bench scripts, prompts (`prompts/`), sweep rows, result TSVs | reuse the prompt set so numbers are comparable |
| `~/.config/llm/llama-swap.yaml` | router on :8080 | the new engine is added as one more route when it is ready |

## Standing constraints

- GPU benchmarks can slow the desktop. Desktop activity does not block or pause GPU tests.
  Check VRAM first. If llama-swap has preloaded `qwen4-35b`, unload it with `llm down` before
  any engine test that needs the card.
- Context sizes are powers of two (65536 / 131072).
- The desktop needs about 1–2.3 GiB of VRAM; the budget for the engine at 131072 context is
  therefore about 22 GiB.
- Putting compute on the graphics queue made the compositor stutter (llama.cpp Vulkan finding) — use a
  compute-only queue.
- Vulkan has been the faster decode backend than ROCm for llama.cpp on this card in earlier tests
  (ROCm was ahead on prefill). That is a property of llama.cpp's kernels, not proof for a new engine.
