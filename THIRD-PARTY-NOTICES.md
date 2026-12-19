# Third-party notices

AMD-Engine is licensed under the MIT License (`LICENSE`). Parts of it are derived from other projects.

## llama.cpp / ggml

<https://github.com/ggml-org/llama.cpp>, MIT License.

Code ported from, generated from or written to reproduce llama.cpp, among it:

- `crates/tokenizer/` — the pre-tokenizer, the BPE merges and the special-token partition are a port of
  `src/unicode.cpp` and `src/llama-vocab.cpp`; `src/unicode_data.rs` is generated from `src/unicode-data.cpp`.
- `crates/quant/` — the dequantisers follow `ggml/src/ggml-quants.c` operation for operation.
- `crates/model/src/ple.rs` and `crates/reference/` — the model's forward pass follows
  `src/models/qwen4exp.cpp`.
- `crates/vision/src/prep.rs` — image preprocessing follows `tools/mtmd/mtmd-image.cpp`.
- `kernels/` — the GPU kernels that decode ggml's block formats and reproduce its arithmetic order
  (`inc/dq.glsl`, `inc/kquant.glsl`, `inc/rope.glsl`, `embed.comp`, `attn_prep.comp`, `gdn_delta.comp`,
  `sample_pen.comp`, `inc/sample_pick_body.glsl`).
- `tools/tensor-dump/` — test tools that link against a llama.cpp build.

Source text included as benchmark input:

- `bench/workloads/long.txt`, `long80k.txt`, `long128k.txt`, `long250k.txt` — each is an instruction
  followed by source files of llama.cpp (`long128k` and `long250k` are built by `tools/build-long128k.py`
  from commit 7466702).

```
MIT License

Copyright (c) 2023-2026 The ggml authors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Strata and hipfire

The design draws on Strata (MIT) and hipfire (Apache-2.0): ideas and measurements, described in
`research/` and `TODO-history.md`. No code of either project is part of this repository.

## scoria

Adapted from [FoxesRCool1’s PR #17](https://github.com/Maggus407/Crimson/pull/17).
Expert batches in the prefill (`crates/engine/src/decode/prefill/batch.rs`) follow the macro batches of
scoria (<https://github.com/thiefyzheng/scoria>, MIT, Copyright (c) 2026 WeiZheng Huang),
`docs/EXP-PREFILL-UB.md`: an idea and measurements. No code of scoria is part of this repository.

## MAD-Engine

MAD-Engine (github.com/sxiii/MAD-Engine) is a fork of this repository under the same MIT licence. Taken
from it: the `tail` position and `--triple` in `tools/needle.py`, `bench/workloads/multilingual.txt`,
and the function `chunked_prep` in `crates/reference/tests/gdn_chunked.rs`.

## Rust dependencies

The crates this workspace depends on are listed with their versions in `Cargo.lock`; each is distributed
under its own licence (MIT, Apache-2.0 or both for nearly all of them).
