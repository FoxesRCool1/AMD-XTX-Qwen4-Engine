# Baseline · state A

Step 03 of the [work list](../../../todo/2026-12-16-h00.md), measured 2026-12-16 on `e57b2b8` before the
first fix. Every number below comes from a tool that runs the same way on B and C. Raw data is in
[`bench/results/H00-20261216`](../../../bench/results/H00-20261216).

## How to repeat it

```sh
cd ~/AMD-Engine-h00          # the tools, never the code under test
A=~/AMD-Engine-h00-a; OUT=$(mktemp -d)
tools/harness/h00_suite.py $A $OUT/host --inputs ~/AMD-Engine          # about 9 min, no GPU
tools/harness/h00_golden.py $A/target/release/crimson --compare bench/results/H00-20261216/golden-a.json
tools/harness/h00_coverage.sh $A >$OUT/coverage.json
tools/harness/h00_quality.py $A --coverage $OUT/coverage.json >$OUT/quality.json
tools/harness/h00_duplicates.py $A >$OUT/duplicates.json
tools/harness/h00_model.py $A >$OUT/model.json
tools/harness/h00_card.py $A $OUT/card                                 # about 6 min, card must be free
tools/harness/h00_gpu_tests.py $A $OUT/gates.jsonl                    # about 25 min
```

For the chat template comparison a CPU-only reference server has to listen on 127.0.0.1:8799 first
(`llama-server -ngl 0 --jinja` from the reference build). Without it that one test skips.

## Existing tests

| Set | Result | Left out |
|---|---|---|
| Length limit, format, clippy, optional features | 4 of 4 pass | |
| Rust workspace, with model and references | 367 pass, 0 fail, 392 to 403 s | 1 skipped (drafter file absent), 142 ignored (card) |
| Rust with `native`, `blink`, `h20-demo` | 204 pass, 0 fail | 2 ignored |
| `q91b` example | 4 pass | |
| Process, terminal, H20, routing and report tests | 31 of 31 commands pass | 3 tests need the Harbor environment |
| GPU gates | 49 pass, **1 known failure (F22)**, 23 min | 92 other ignored tests, see below |

**Two failures belong to A.** The unstable test F12 passed in all of these runs. It failed once in 400 runs
on a single core and once in public CI. The gate `tier::shallow_equals_ring` fails every time. It last passed
on 11 December. `git bisect` over the engine, GPU and kernel changes since then points to `8e1e011` of 12 December,
which was checked on another card only. Cause and effect are in F22. `prefill_pad` with the Q8 cache fails for
the same reason and was recorded as open on 12 December.

**Passing can mean "not checked" (F16).** The same Rust tests ran first without model and references, as in CI
or a fresh clone. Cargo reported the same totals and no failure, but at least 42 of the 368 workspace tests
had returned early. With the inputs, 41 of them really ran and passed.
[List](../../../bench/results/H00-20261216/host-a/bare-skipped.jsonl). `h00_suite.py` counts them as `skipped`.
Tests that return without a message are not caught.

**Ignored GPU tests.** Only a fixed list of 50 gates runs, all used by earlier card scripts from this desktop.
A first attempt to run every ignored test was stopped. It reached `spec_equals_plain`, which has reset this
card next to a desktop before. The test refused to start on its own, nothing happened to the card. It
stays excluded and needs a text console. The rest are measurements, need special files or were never
run from a script. They are OPEN, not passed.

## Frozen sessions

[`golden-a.json`](../../../bench/results/H00-20261216/golden-a.json) holds 15 synthetic sessions: every request
the agent sent, its events, tool order, project files, exit code, and the token IDs of each request as
hashes from the real template and tokenizer. Streams arrive in seven-byte pieces, tool arguments of two
calls interleaved. Three repeats were identical. A single added space in a recording is reported (exit 1).

They also freeze behavior that is worth a look later:

- One malformed, unknown or not permitted tool call ends the whole turn with an error. The next input works.
- Those turns still end `agent chat` with exit 0. The error is only in the event stream.
- In no session did tool text, quoted markers or JSON in prose start a tool or change a project file.

## Speed and memory on the RX 7900 XTX

Serving defaults (131,072 context, Q8 cache, MTP depth 2), cold prompts, seeds 1 to 5, clocks at `high`,
Mesa 26.3.1, Linux 7.3.6. Two complete runs of the same build. All 30 texts were identical between them.

| Prompt | Tokens | Decode tok/s, run 1 / 2 | Δ | Prefill tok/s, run 1 / 2 | Δ | First token ms |
|---|---:|---:|---:|---:|---:|---:|
| copy | 1,307 | 291.9 / 296.4 | +1.5 % | 5,349 / 5,275 | −1.4 % | 252 / 255 |
| long | 19,505 | 329.9 / 328.8 | −0.3 % | 5,177 / 5,027 | −2.9 % | 3,775 / 3,888 |
| reason | 407 | 309.4 / 309.0 | −0.1 % | 3,773 / 3,782 | +0.2 % | 115 / 115 |
| qwen-toolcall | 10,542 | 372.4 / 374.9 | +0.7 % | 5,205 / 5,184 | −0.4 % | 2,033 / 2,041 |
| long80k | 65,291 | 321.6 / 323.6 | +0.6 % | 5,100 / 5,107 | +0.1 % | 12,811 / 12,793 |
| long128k | 127,998 | 289.1 / 288.5 | −0.2 % | 5,030 / 5,023 | −0.1 % | 25,456 / 25,492 |

**Noise.** The same build differs by up to 1.5 % in decode and 2.9 % in prefill between two runs. A single
pair cannot prove the targets of "under 1 % loss" in H00.06 and H00.5. Those need interleaved runs.

| Server state | Process memory | Card total, desktop included |
|---|---:|---:|
| Started, model not loaded | 212 MiB | 1.6 GiB |
| Loaded, after 128K prompts | 11.5 GiB, of it 427 MiB private | 22.9 GiB of 24.0 |
| Unload confirmed | 517 MiB | 1.6 GiB |
| Loaded again by a request, 1.5 s | 11.3 GiB | 22.9 GiB |
| Asleep | 517 MiB | 1.6 GiB |

The server used no measurable CPU time while idle for 10 s. After the first load about 300 MiB more stay in
the process than before it. They did not grow with the second load. Step 08 checks 100 cycles. The release
of the card was complete when the server answered.

Terminal without a model ([`measure.py`](../../../tools/cli/measure.py), project without Git): 0.0 % CPU over 20 s
idle, 3.8 MiB private memory, input visible after 16.8 ms and settings after 18.8 ms (p95, with a frame
limit of 17 ms), direct status question answered in 2.0 ms (p95). Git projects follow in step 08 (F02).

## Code

326 production files, 65,845 lines, 2,167 functions. Length, complexity and nesting are Clippy's. Coverage counts
the Rust host tests only, so code that needs the card or is tested from Python shows low values.

| Signal | Functions in A |
|---|---:|
| 80 lines or more | 90 |
| 150 lines or more | 26 |
| Complexity 20 or more | 21 |
| Blocks nested deeper than four levels | 156 |

### Ten functions to look at first

Sorted by how many signals meet: length, complexity, nesting, ten or more changes since 4 December, under
50 % host coverage. A long function alone is no reason to change it.

| Function | Lines | Complexity | Changes | Coverage | Why, and what speaks against a change |
|---|---:|---:|---:|---:|---|
| `drive` `agent/src/runtime.rs:64` | 163 | 24 | 19 | 47 % | All five signals. The turn loop, highest risk |
| `cli` `agent/src/lib.rs:73` | 323 | 44 | 22 | 74 % | Highest complexity of all. Named in Q02 |
| `start_interruptible` `server/src/startup.rs:26` | 357 | 36 | 7 | 68 % | Longest function. Named in Q02 |
| `panel_result` `agent/src/ui/panels.rs:5` | 251 | 25 | 6 | 15 % | Most nested in the agent. PTY tests cover part of it |
| `command` `agent/src/mcp.rs:156` | 156 | 22 | 7 | 0 % | Permissions and dispatch in one function |
| `serve_jobs` `server/src/engine_worker/jobs.rs:17` | 151 | 23 | 6 | 0 % | Needs the card to test |
| `group` `agent/src/runtime/group.rs:29` | 193 | 27 | 9 | 61 % | Owns tool dispatch |
| `open` `agent/src/session.rs:134` | 156 | 18 | 13 | 80 % | F04, F05. Named in Q02 |
| `resume` `engine/src/spec/resume.rs:28` | 168 | 27 | 10 | 8 % | Cache reuse rules. Needs card gates first |
| `with_seqs` `engine/src/decode/build.rs:13` | 307 | 11 | 21 | 16 % | Long but mostly linear setup |

`record_window`, `pf_moe`, `record`, `new` in `gpu` and other recording functions are long, linear command
lists for the card. `reference::attn` is the independent oracle. None of them is a candidate by itself.

Files with the most shared signals: `engine/src/matvec.rs`, `engine/src/decode/prefill/build.rs`,
`agent/src/lib.rs`, `engine/src/decode/build.rs`, `gpu/src/lib.rs`, `agent/src/runtime.rs`,
`engine/src/spec/session.rs`, `engine/src/decode/prefill/attn.rs`, `agent/src/swarm.rs`,
`engine/src/decode/prefill/moe.rs`. 54 production files have 350 lines or more. No file breaks the limit
of 400 except the generated Unicode table.

### Duplicates

28 exact groups of at least 60 tokens in Rust, 74 with names and values replaced, 126 exact groups in shaders
and 7 in Python. The ten largest in Rust:

| Tokens | Places | First reading |
|---:|---|---|
| 276 + 141 + 79 | `decode/build.rs:81-137`, `decode/scratch.rs:18-75` | Same scratch setup twice. Candidate |
| 272 + 126 + 63 + 63 | `decode/pair.rs:159-219`, `decode/split.rs:195-247` | Two decode paths. Check with card gates |
| 261 + 128 | `server/src/ngram.rs:30-71`, `server/src/profile.rs:44-88` | Candidate, no hot path |
| 137 | `model/src/lib.rs:24-39`, `vision/src/lib.rs:14-29` | Same GGUF helper in two crates |
| 130 | `reference/src/lib.rs:299`, `reference/src/mtp.rs:76` | Inside the oracle, leave |
| 101 | `decode/pair/draft.rs:150`, `decode/split.rs:358` | With the second group |
| 100 | `attn/sparse.rs:295`, `decode/prefill/attn.rs:88` | Recording code |
| 98 | `decode/step.rs:268`, `:307` | Same file |
| 83 | `quant/src/lib.rs:76`, `:100` | Independent reference, leave |
| 80 | `decode/prefill.rs:52`, `vit/record.rs:4` | Recording code |

Rules that are equal in meaning but not in text, such as the two queue limits (F01), are not found this way.
Step 13 looks for them by hand.

### Module graph

The workspace crates have no cycle. `cli` → `agent` → optional `server` → `engine` → `gpu`, with `model`, `gguf`,
`quant` and `vision` below. `reference` is used by tests only.

| Crate | Modules | Edges (estimate) | Cycles |
|---|---:|---:|---|
| `agent` | 26 | 125 | **One group of 21 modules.** Nearly every file starts with `use super::*` |
| `engine` | 14 | 34 | One group of 8 around `decode` and `weights` |
| `server` | 11 | 18 | `budget` ↔ `worker` |

### Model assumptions

The [list](../../../bench/results/H00-20261216/model-a.json) has every place outside engine, card code and
kernels. In the agent these are few, which helps H00.5:

| Kind in `agent` | Places | Examples |
|---|---:|---|
| Context sizes | 14 | Fixed steps 16,384 to 262,144 in `control.rs`, limits in `lib.rs`, `backend.rs` |
| Image tokens and projector | 10 | `<\|image_pad\|>` in `backend.rs:119` |
| MTP and n-gram table | 9 | Checks of `config["ngram"]` in `prefix.rs`, `shadow.rs`, `route.rs` |
| Role marker | 2 | `<\|im_start\|>` as prefix boundary in `backend/prefix.rs:5` |
| Model name | 2 | `control.rs:292`, `shadow.rs:44` |

`decision` is bound to one weight file by its hash. The tool-call and thinking formats live in `server/src/text`
and `template`. Step 17 classifies every place.

## Open after this step

| Open | Next command or step |
|---|---|
| 4K, 32K and tool-wait cells, the H19 and H20 matrices on this card | Steps 08, 11 and 29 |
| Idle load of the terminal in Git projects with 100, 5,000 and 20,000 files | Step 08, F02 |
| Decide about F22 | Step 13 or 14. Changes generated texts, so it needs the KL gate and the user's word |
| `spec_equals_plain` on state A | `tools/console-repro.sh` on a text console, only with the user present |
| Three Harbor adapter tests | Harbor environment as in [H12](../h12.md) |
