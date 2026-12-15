# Supporting more Qwen4 models in AMD-Engine

**Proposed work · 13 December 2026 · Outside the active [task queue](../TODO.md)**

**First deliverable.** Run a second quantization of Qwen4-35B-A3B from the same
server binary, with the current UD-IQ4_XS path preserved. Then qualify one
different model size against its own reference. Choose the files from evidence
in QM04–QM06 and QM31. No additional checkpoint is qualified by this plan.

Start with **QM01**. Work in order within a milestone. Record the revision,
test command, result and evidence beside each completed box. Mark a conditional
task inapplicable only with the reason and the profile it applies to. A failed
check leaves that feature unavailable for that profile.

| Milestone | Work | Evidence needed to move on |
|---|---|---|
| A. Protect the current model | QM01–03 | Reproducible configuration, correctness and timing controls |
| B. Choose a real second quant | QM04–06 | Pinned files, tensor differences, kernel coverage and memory budget |
| C. Share loading and configuration | QM07–13 | Strict validation, unambiguous selection and tested flag precedence |
| D. Run the second quant | QM14–22 | CPU reference, correct GPU text generation and supported feature list |
| E. Qualify and enable it | QM23–30 | Quality, cache, API and regression results for the exact build |
| F. Support another size | QM31–39 | A second verified shape using the same front end |
| G. Maintain each supported profile | QM40–43 | Repeatable tests, compatibility table and rollback instructions |

**Order of work.** Run A–E, then G for the first new quantization. Repeat B–E
and G for another quantization of that shape. Use F and G when the dimensions
or computation change. QM43 stays pending until the release conditions apply.

**Scope.** Keep one loaded language model per server process. Reuse the Vulkan
runtime, API, scheduler and GGUF reader wherever their contracts hold. Select
specialized kernels once when loading or recording commands. Keep runtime model
selection out of the token loop. Live model switching, arbitrary GGUF execution,
multi-GPU inference and automatic downloads are separate projects.

## Starting point and test rules

The working tree already has [directory discovery](../crates/model/src/discover.rs),
[layout verification](../crates/model/src/verify.rs), [profile selection](../crates/server/src/profile.rs)
and a CPU-only `--print-config`. Both known MTP revisions share one verified
layout. [Configuration](../crates/model/src/config.rs) checks one shape, and the
[tensor rules](../crates/model/src/verify/layout.rs) describe one quantization.
Detecting a file, accepting its layout, generating correct text and recommending
settings are separate decisions.

- **Host** means local CPU-only inspection, builds, tests or offline comparisons.
  Run `./check.sh --quick --locked` while iterating and `./check.sh --locked` for
  each completed milestone that changes code. Record which real fixtures were present.
- **R9700** means the remote Radeon AI PRO R9700 only. Follow `AGENTS.md` and the
  private `bench/results/r9700-20261212/README.md`. Build locally. For separate
  GPU tests use the documented SSH options, identity checks, exports, memory checks
  and exclusive card lock. Run serially. If SSH fails or the card changes, stop GPU
  work and report it. Never fall back to the local GPU.
- **For every performance change**, run the following command from the private
  checkout against the existing R9700 snapshot. Retain the original prompts,
  client, model files and reference snapshots. Check hashes, lengths and replay
  results before interpreting timing. Repeat noisy results.

  ```sh
  bash bench/results/r9700-20261212/candidate.sh
  ```

- **Release only.** Reserve the local RX 7900 XTX for the final test immediately
  before an authorized master push. At that time follow [CLAUDE.md](../CLAUDE.md)
  and the [local regression protocol](../bench/PROTOCOL.md#xtx-regression-check)
  using the local baseline. This plan authorizes neither a GPU run nor a push.

## A. Protect the current model

- [ ] **QM01 · Host · Record the control build.** Capture HEAD, the working diff,
  untracked source files, enabled features, toolchain, shader hashes and launch
  environment. Include the current discovery and profile changes even if uncommitted.
  Verify both shards against [setup](../docs/setup.md#get-the-model). Keep control
  and candidate binaries in separate target directories. Store machine-specific
  results privately under `bench/results/`.
- [ ] **QM02 · Host · Freeze observable defaults.** Save normalized `info`,
  `quant-check`, `--print-config` and lazy `/v1/models` fixtures for both MTP
  revisions. Exclude timestamps and local paths from comparisons. Assert 912 tensors,
  40 trunk layers plus MTP, 131072 context, one sequence, Q8 K/V, dense prefill,
  depth 2, margins 0.5 and 1, 40960 static shortlist entries and current suffix,
  parking and sampling policies. Cover 65536 F16 and 262144 tiered separately.
- [ ] **QM03 · R9700 · Establish comparability before edits.** Run the prescribed
  candidate script on the control. Review the [Q8 results](../research/2026-12-12-q8-quality.md)
  if output hashes differ. The writer and prefill defaults can differ from the
  snapshot. Reproduce the documented compatible settings in a separate control
  where needed. Keep current-default correctness evidence separate. Record any
  unresolved mismatch as incomparable and preserve the frozen files.

**Exit check.** A reviewer can reproduce the original invocation and distinguish
pre-existing output differences from changes introduced by this work.

## B. Choose a second quantization before changing the loader

- [ ] **QM04 · Host · Inventory candidates.** Start with same-shape, two-shard
  files that retain the bundled IQ4_NL table. The [existing inventory](../research/04-external-references.md)
  suggests UD-IQ4_NL, UD-Q4_K_S and UD-Q4_K_M as candidates to inspect. Verify
  current metadata and availability. Record source, revision, file sizes, checksums,
  tokenizer, template, MTP revision and table identity. Never overwrite the control.
- [ ] **QM05 · Host · Produce a tensor-by-tensor comparison.** Run the existing
  commands below with an explicit first shard. Save stderr and exit status.
  A nonzero result for an unsupported layout is expected. If a reader or shape
  check stops early, inspect the headers with [ggufdump.py](../tools/ggufdump.py).
  Distinguish parse errors, missing shards, incompatible dimensions and type changes.
  Capture every changed tensor's role, layer, dimensions, type, stride, bytes and shard.

  ```sh
  cargo build --release --locked -p cli -p server
  target/release/amd-engine info
  target/release/amd-engine-server --print-config
  target/release/amd-engine --model "$FIRST_SHARD" quant-check
  ```

- [ ] **QM06 · Host · Rank and select one candidate.** For each changed role fill
  the table below with an implementation name, a missing operation or a justified
  inapplicable entry. Estimate peak VRAM and host RAM including scratch and K/V.
  Prefer a feasible candidate with the fewest missing operations and a matching
  independent reference. Record the intended benefit and revise the effort estimate.
  If none qualifies, name the smallest missing capability before starting kernel work.

| Tensor role | CPU reader / reference | Single-token decode | Prompt prefill | Verification and drafts |
|---|---|---|---|---|
| Embedding and output head | Row decoding | Embedding and logits | Batched input and head | Gathered shortlist and MTP input |
| Attention, recurrent layers and mixers | Fused row ranges | Projections and state | Matrix products and chunk state | Multi-column reads and rollback |
| Routed and shared experts | Expert strides and scales | Gate, up and down | Packed routes and fused products | Repeated and distinct experts |
| Per-layer embedding (PLE) | Host lookup and row format | Injection | Batched lookup | History across accepted tokens |
| MTP block | Block-specific types | Draft step | Prompt preparation | Chained drafts and verification |

**Exit check.** One named file set has an auditable implementation checklist.
A supported number format in one operation does not imply support in every row.

## C. Share loading and configuration without weakening validation

- [ ] **QM07 · Host · Separate inspection from execution.** Split metadata parsing
  from the supported-shape check in [config.rs](../crates/model/src/config.rs).
  Preserve structural validation, checked arithmetic and bounds checks during
  inspection. Require a verified shape and layout to construct executable
  [Weights](../crates/model/src/load.rs). Keep the original refusal tests.
- [ ] **QM08 · Host · Describe the verified model.** Separate architecture and
  dimensions from per-tensor formats, tokenizer identity, MTP revision, effective
  PLE table and optional projector. Give each supported layout a stable identifier.
  Record capabilities for text, draft decoding, vision, cache formats and sequence
  counts. Require explicit implementation coverage before enabling a capability.
- [ ] **QM09 · Host · Express the original layout first.** Move shared tensor names,
  shapes and shard roles into reusable rules. Preserve format checks per layer,
  including block 40. Compare all 912 roles with the current loader. Test duplicate
  names, altered shapes, swapped formats with identical counts, truncated shards,
  invalid offsets, bad split indices and missing tensors. Reject before GPU access.
- [ ] **QM10 · Host · Add the candidate as inspection-only.** Encode the verified
  differences from QM05. Report the first incompatible role and the expected and
  observed values. Make missing kernels visible through the CLI. Keep startup
  disabled for the new layout in standard builds until QM28.
- [ ] **QM11 · Host · Unify model selection.** Use the same resolver for server,
  CLI and benchmark hashes. Preserve `--model` over `AMD_ENGINE_MODEL`, then
  `./models/`, the XDG data directory and the original Downloads fallback.
  Group shards once, check completeness and inspect actual metadata. Add single-file
  or other split counts only for a target that needs them. Exclude projectors,
  draft-only files and standalone tables. List ambiguous matches and require
  `--model FILE`. Never silently replace a bad explicit selection.
- [ ] **QM12 · Host · Resolve settings one field at a time.** Keep explicit flags,
  including zero values and disabling flags. Apply supported environment overrides
  to omitted fields, then verified defaults. Resolve context before K/V, K/V before
  prefill, sequence count before cache sizing and draft depth before shortlist.
  Keep request-level sampling over server defaults. For incompatible explicit
  settings, name the conflict and allowed values. Never silently change precision.
- [ ] **QM13 · Host · Test the public behavior.** Extend [startup tests](../crates/server/tests/profile.rs)
  and scripted HTTP tests. Run the matrix below with isolated directories, then
  both real file sets. Check that the CPU preview never opens Vulkan or a listener.
  Compare effective settings with lazy server metadata. Omit local paths from HTTP.
  Keep GPU-dependent values pending until the device is known.

| Input | Expected result |
|---|---|
| Original pair renamed, unrelated files beside it | Same verified profile and defaults as QM02 |
| Two enabled profiles in one folder | Deterministic ambiguity message listing both first shards |
| Explicit file plus conflicting environment path | Explicit file wins, even if it fails validation |
| Missing shard or unsupported model in the selected folder | Actionable diagnostic, no unrelated model loaded |
| Original profile with `--ctx 65536` | F16 K/V and F16 prefill |
| Add `--kv q8`, then `--prefill split` | Q8 selects dense automatically, explicit split wins |
| `--temp 0 --spec 0 --park 0 --no-suffix` | Zero values survive, shortlist inactive, other fields retain defaults |
| Request supplies one sampling value | Only that value overrides the resolved mode-specific defaults |

**Exit check.** The original configuration and negative tests pass unchanged.
The candidate can be described accurately without starting inference.

## D. Implement one additional quantization

- [ ] **QM14 · Host · Establish the candidate CPU reference.** Extend [quant](../crates/quant/src)
  for missing block decoders. Compare known blocks, extreme values and first and
  last rows with the independent GGML reference. Verify fused slices and expert
  strides. Compare [CPU forward passes](../crates/reference/src) with matching
  llama.cpp CPU dumps for text, code, chat, multilingual prompts and chunk boundaries.
- [ ] **QM15 · Host · Plan memory before upload.** Reuse [weight placement](../crates/engine/src/weights/plan.rs),
  [decoder sizing](../crates/engine/src/decode/build.rs) and prefill scratch calculations.
  Include BAR fallback, staging, expert placement, PLE residency, K/V, indexer,
  checkpoints, draft buffers, shortlist and optional vision. Test exact fit,
  one byte short, split versus shared heaps and integer overflow. Coordinate with
  the [Radeon planner](2026-12-12-radeon-7000.md) and [n-gram plan](2026-12-12-ngram.md).
- [ ] **QM16 · Host · Bind kernels at load time.** Map each verified role and
  operation to a concrete implementation before recording commands. Keep the current
  specialized path and build flags intact. Reuse existing shaders when their block
  size, packing and arithmetic agree. Compile only the necessary new variants via
  [build.rs](../crates/gpu/build.rs). Test that a missing operation refuses a load.
  Provide an opt-in qualification build for QM17–27. Require an explicit model
  file in that build for unqualified layouts, check all requested capabilities
  and exercise the same loader and server code that will ship. Never bypass
  validation to collect test results.
- [ ] **QM17 · R9700 · Verify upload and individual products.** Check device hashes
  against each mapped tensor and verify host-only table placement. Run synthetic
  and real-weight cases for matrix-vector and matrix-matrix products, including
  partial tiles, offsets, multiple columns and the last expert. Save the first
  divergent row and reference values before investigating end-to-end failures.
- [ ] **QM18 · Host → R9700 · Bring up plain decode.** Connect embedding, recurrent
  layers, attention, mixers, shared and routed experts and the final head. Start
  with one sequence, F16 K/V, no speculation or suffix proposals, no projector
  and no cache reuse. Use the qualification build from QM16.
  Compare intermediate residuals, routes, state, logits and greedy token IDs.
- [ ] **QM19 · Host → R9700 · Bring up prefill.** Cover dequantization, packed
  expert products, scales and each supported [prefill format](../crates/engine/src/decode/prefill/format.rs).
  Compare incremental and batched execution. Exercise empty padding, partial tiles,
  chunk size minus one, exact chunks, chunk size plus one and irregular splits.
  Check the [causal prefix case](../crates/engine/tests/prefill/boundary.rs).
- [ ] **QM20 · Host → R9700 · Restore speculation.** Check embedding row stride
  in [mtp_in.comp](../kernels/mtp_in.comp), draft weights, shortlist gather, full
  head, rejection, rollback and suffix proposals. Run `mtp_vs_reference`, `mv_cols`,
  `window_vs_steps` and `spec_equals_plain` for the supported depths. Compare
  greedy and seeded output with plain decoding on the same weights.
- [ ] **QM21 · Host → R9700 · Restore long-context and cache features.** Exercise
  Q8, tiered history, wraparound, checkpoints, park and restore, cancellation,
  cold reload and two sequences separately. Compare resumed output with a cold
  replay. Reuse the [long-context cases](2026-12-12-long-context-quality.md) for
  retrieval near the supported limit. Test that changing weights, tokenizer, PLE or cache layout invalidates
  reusable state. Record peak host and device bytes for each supported mode.
- [ ] **QM22 · Host → R9700 · Check optional vision.** Verify projector provenance,
  output width, image IDs, position handling and scratch fit. Test streamed and
  resident placement where feasible, image logits, repeated-image cache hits and
  mixed text/image requests. Reject an incompatible projector. Keep unqualified
  features explicitly unavailable and continue qualifying the text profile.

**Exit check.** One candidate generates correct text through both prefill and
decode. Every advertised optional path has its own passing evidence.

## E. Qualify, tune and enable the profile

- [ ] **QM23 · Host → R9700 · Prepare independent quality references.** Give the
  candidate a separate `Q91B_ROOT` with its exact tokenizer, scored positions and
  matching llama.cpp CPU and Vulkan references. Generate any GPU references only
  on the rental. Pin reference tool versions and file hashes. Confirm the harness
  reads the selected model and vocabulary. Never reuse UD-IQ4_XS logits for another quant.
- [ ] **QM24 · R9700 → Host · Run the quality checks.** Follow the [seven-set procedure](../tools/q91b/README.md)
  with the proposed serving settings. Verify transferred hashes and score all seven
  sets offline with `q91b --gate`. For each set require mean KL(Vulkan ‖ engine)
  at most KL(CPU ‖ Vulkan) and at least the CPU count of Vulkan top-choice matches.
  Require pooled NLL shift within two paired standard errors. Check cache accuracy
  separately with `kv_q8_vs_f16` when applicable. Reject incomplete evidence.
- [ ] **QM25 · R9700 · Exercise the server.** Run OpenAI and Anthropic requests,
  streaming, forced tools, thinking on and off, stop handling, context limits,
  cancellation and cache replay. Confirm IDs, usage, output lengths and the active
  profile. Treat a clean startup alone as insufficient evidence.
- [ ] **QM26 · R9700 · Choose defaults by measurement.** Start from the simplest
  passing configuration. Vary one of K/V, prefill mode, chunk size, speculation
  depth, shortlist and suffix policy at a time within available memory. Include
  copy, long, reasoning, code and tool calls. Record load time, first-token latency,
  prefill and decode rates, draft acceptance, peak VRAM, GTT and host RAM. Retain
  quality-passing settings and publish their tested scope. Avoid startup autotuning.
- [ ] **QM27 · R9700 · Protect UD-IQ4_XS.** Repeat the prescribed candidate run
  with the original model and compare only against the R9700 snapshot. Check
  per-prompt medians, seeds 1–5, output hashes, lengths and cache replay. Separate
  a settings mismatch from a slowdown. Investigate noise with repeats. Block a
  repeatable regression or an unresolved comparison. Record new-model timings as
  observations only. Different weights cannot establish an engine speedup.
- [ ] **QM28 · Host · Enable the verified profile.** Register its exact layout,
  capability flags and measured settings in [server profiles](../crates/server/src/profile.rs).
  Keep an explicit way to select the original files. Verify CLI, HTTP and benchmark
  identities agree. Re-run the QM13 matrix and all host checks on the final build.
- [ ] **QM29 · R9700 · Verify what will ship.** Recheck both profiles on the
  final binary, including no-flag discovery with one compatible model, explicit
  overrides and lazy reload. Repeat QM24–27 for any changed execution settings.
  Confirm the original default still selects its original commands and buffers.
- [ ] **QM30 · Host · Record the milestone.** Write a local compatibility row
  for each tested revision and feature. Include unsupported modes, required RAM,
  tested context sizes, quality verdicts and links to reproducible evidence.
  Document disabling the new registration and restoring the original invocation.
  Continue to QM40 for this quantization. Start QM31 only for another shape.

## F. Add one genuinely different Qwen4 size

Start only with a real, pinned target. A change of quantization alone does not
exercise this milestone. Avoid replacing the optimized 35B implementation with
a generic path before identifying which dimensions actually differ.

- [ ] **QM31 · Host · Compare architectures.** Obtain the target's config, GGUF
  headers, tokenizer, template and reference implementation. Compare hidden width,
  layer order, attention and K/V heads, RoPE, recurrent state, expert count and
  selection, mixer streams, PLE, MTP and vocabulary. Classify each difference as
  a dimension, weight layout or different computation. Estimate fit on the rental
  and target deployment separately. Re-estimate work from this comparison.
- [ ] **QM32 · Host · Decide the implementation boundary.** Reuse the existing
  layer implementation where math and data flow agree. For a different block
  type, such as a dense feed-forward block in place of routed experts, define
  a separate implementation and reference test. If the computation graph differs
  substantially, scope a separate backend behind the common loader and API.
  Keep unknown architectures rejected.
- [ ] **QM33 · Host · Define one source of dimensions.** Describe supported shapes
  and per-layer kinds explicitly. Derive attention indices, state counts, MTP
  location, fused row ranges, tensor views and CPU iteration from the selected
  shape. Preserve divisibility, layout and range checks. Compare derived 35B
  values to the original constants before introducing a second specialization.
- [ ] **QM34 · Host · Recalculate all buffers.** Audit [step offsets](../crates/engine/src/decode/layout.rs),
  scratch, command arguments, [K/V sizing](../crates/engine/src/attn/room.rs),
  recurrent state, verification windows and checkpoints. Replace fixed layer and
  cache counts in estimates and CLI bounds. Test alignment, non-overlap, overflow,
  per-sequence limits and host/device agreement for both shapes.
- [ ] **QM35 · Host → R9700 · Specialize the compute path.** Audit constants in
  [decode](../crates/engine/src/decode.rs), [attention](../crates/engine/src/attn.rs),
  [MoE](../crates/engine/src/moe.rs), [GDN](../crates/engine/src/gdn.rs),
  mixers, prefill and GLSL includes. Generate or select the necessary variants
  for the new shape. Verify workgroup limits and shared memory. Compare each
  changed block against its CPU output before chaining blocks.
- [ ] **QM36 · Host → R9700 · Adapt tokens and output.** Validate BPE rules,
  special and stop IDs, chat rendering and tool markers. Derive head rows,
  sampler slices and final partial slice from the target vocabulary. Verify the
  highest valid token ID. Regenerate or disable the static draft vocabulary if
  token IDs differ. Recheck sampling, detokenization and streaming boundaries.
- [ ] **QM37 · Host → R9700 · Make optional components truly optional.**
  Where the target lacks MTP, remove required draft views, allocations and
  commands as well as disabling drafts. Do the same for absent PLE, indexer,
  shared experts or vision where relevant. Test explicit unsupported flags
  and demonstrate a minimal text-only load with no phantom memory charges.
- [ ] **QM38 · Host → R9700 · Qualify the second shape.** Apply QM07–13 to
  the new shape and repeat QM14–30 with its own data. Reuse the results of
  QM33–37 where they already cover a check on the same build. Rebuild tokenized
  corpora and scoring masks if needed.
  Validate reference coverage before applying a quality decision. If context
  or vocabulary makes the existing gate inapplicable, document and validate
  a replacement before advertising support. Never count skipped cases as passes.
- [ ] **QM39 · Host · Close the redesign.** Compare both shapes' implementation
  differences. Extract only proven common code. List remaining fixed assumptions,
  identify which need a specialization for another model and document how to
  add the next validated profile without touching the 35B token loop.

## G. Maintain each supported profile

- [ ] **QM40 · Host · Add model-free CI fixtures.** Cover metadata parsing,
  supported and rejected layouts, directory ambiguity, precedence, shape-derived
  sizes and missing kernels without uploading weights to CI. Keep integration
  tests with real weights separate and identify absent fixtures explicitly.
- [ ] **QM41 · Host · Update the guides.** Align [README](../README.md),
  [setup](../docs/setup.md), [server options](../docs/server.md),
  [benchmarks](../docs/benchmarks.md) and [contribution scope](../CONTRIBUTING.md).
  Include one default command, one explicit model, one partial override,
  `--print-config`, unsupported model diagnostics and rollback instructions.
- [ ] **QM42 · Host · Review the evidence.** For each profile record artifact
  revision and hashes, architecture, enabled features, effective settings,
  tested hardware, contexts, memory peaks, numerical results, output hashes,
  timing spread and unresolved limitations. Keep raw logs private. If a new
  profile fails, disable its registration and rerun the original model checks.
- [ ] **QM43 · Release only · Check the original XTX path.** Only when a master
  push is separately authorized and imminent, perform the local safety and
  regression checks described above. Compare like-for-like output and settings
  on that device, including the deployed context and any affected vision path.
  Keep the previous default if the comparison is inconclusive.

**Definition of done for each new profile.** Users can select it explicitly or
by placing one complete compatible file set in the model folder. Settings left
out of the command use verified defaults. Explicit settings survive or produce a
specific error. All advertised paths pass their own reference checks, and the
existing UD-IQ4_XS path retains its correctness and performance evidence.
