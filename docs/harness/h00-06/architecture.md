# H00 steps 13–16 · Architecture of B

[The adapter migration](../h00-5/README.md#architecture-and-migration-inventory) extends these measurements through step 30. See the [release review](../h00-5/step30.md) for scope and rollback.

[Step 16 follow-up](step16-followup.md) covers the transcript cursor, workspace verification, Side controls and fresh XTX measurements.

For the format 6 checkpoint, see the [RC2 architecture comparison](step16.md#architecture-and-xtx-comparison)
and the [full directed graphs](../../../bench/results/H00-20261216/step16/comparison.json).
This page records the refactoring through RC1.

The reference is [A](state-a.md) at `e57b2b8`. The start of this pass is
`5e06ca1`. The candidate is `8a77ee4`. See [acceptance and residual risks](acceptance-b.md)
and the [machine comparison](../../../bench/results/H00-20261216/phase3/comparison.json).
The comparison includes all workspace edges by kind and the module cycle estimates.
[Raw B measurements](../../../bench/results/H00-20261216/phase3/quality-b.json)
include the full module graphs and per-file and per-function counts. These
Clippy lengths omit blank lines and comments. They differ from physical spans.

## Dependency direction

Selected production calls before this pass, with optional native edges included.

```mermaid
flowchart LR
  CLI --> agent
  agent --> cliFn["cli: flags, session, engine, dispatch"]
  cliFn --> open["open_at: paths, locks, schema, projection"]
  cliFn --> native["server startup"]
  native --> worker --> engine --> gpu
  engine --> model
  engine --> vision
  build["resident constructor"] --> layout1["step scratch"]
  batch["column allocator"] --> layout2["step scratch copy"]
```

B keeps the HTTP and local worker paths on the same server configuration.

```mermaid
flowchart LR
  CLI --> agent --> invocation
  invocation --> action["Action.open"] --> session
  session --> opening --> leases
  session --> schema
  invocation --> target["Target.connect"] --> native["server startup"]
  agent --> dispatch --> chat
  agent --> budget
  native --> flags --> profile
  native --> report
  native --> worker --> engine --> gpu
  engine --> model
  engine --> vision
  resident --> layout["Scratch.layout"]
  columns --> layout
```

The arrows to the profile in the second chart represent input from the
parsed flags via startup. Workspace edges rose from 35 at A to 41 before
step 13. All six additions were edges to stdio in earlier steps. There
are still 41 at B, seven development edges and zero build edges between
workspace members. External build tools are outside that count. Native
agent → server is optional. Engine tests use benchrun, reference, template
and tokenizer. The runtime kernels use none of the UI or HTTP interface.
The new manifest check rejects direct reverse edges, including renamed
or target-specific dependencies. Cargo checks transitive cycles.

| Module estimate | A modules / edges | Before | B | Largest cycle at B |
|---|---:|---:|---:|---:|
| Agent | 26 / 125 | 28 / 137 | 30 / 146 | 22 |
| Server | 11 / 18 | 11 / 20 | 10 / 20 | 2 |
| Engine | 14 / 34 | 14 / 34 | 14 / 34 | 8 |

These text matches include imported names and omit indirect dispatch. The
agent still couples chat, tools, live events and history through State and
Store. The two small server components involve worker and budget, and
engine_worker and rounds. Decoder and kernel recording share buffer types.
Check those components again when extracting adapter interfaces. Moving
the types without separating ownership would retain those dependencies.

## Changes and independent checks

Lengths below give Clippy lines, followed by cognitive complexity in parentheses.

| Responsibility | A | Before | B | Risk and check |
|---|---:|---:|---|---|
| Agent entry | 323 (44) | 304 (42) | cli 78 (9), parse 138 (15), dispatch 67 (15) | Keep flag precedence, offline paths and worker joining. Q-T02–04 |
| Server entry | 357 (36) | 355 (34) | start_interruptible 95 (12), report 68 (6), images 50 (5) | Keep sampling, plan and config sources. Q-T02–03, Q-T07 |
| Session opening | 156 (18) | 128 (13) | open_at 34 (3), lease 37 (6), load_projection 34 (4) | Writer before native load, read-only projection, backup and rollback. Q-T05 |
| Resident decoder | 307 (11) | 307 (11) | with_seqs 231 (11) | Same arena offsets, column scaling and rollback. Q-T08 |

The option match stays together to preserve the order of positional values,
repeated options and errors. The next split should follow a change in the
command contract. The decoder still owns the acquisition sequence. Changes
to it need an allocation-failure test at each ownership transfer. Prefix,
parking and shared speculative state in engine/spec/session stay together.
The relevant failure is a leaked or reused seat, so the checks exercise
fork order, pressure, growth and rejection before any further split.

* A caller creates one runtime and joins its worker on return, including
  error returns. Option validation now precedes widening direct intents.
  The latter remains process-wide after a successful invocation. An embedded
  multi-client API would have to own this switch per client.
* The action opens the session before Target allocates the model. The
  session owns the writer or reader file. The side-question wait remains a
  bounded synchronous wait at entry. The writer deliberately spans model
  awaits. Read-only projections can proceed until collection takes an
  exclusive object-directory lease. Schema owns backup and migration.
  A failed open drops local files. The SQLite transaction never spans an
  asynchronous model call. The workflow lease is shorter than the writer.
* Startup validates the numeric loopback address before model selection.
  Device and prefill selection still mutate process-wide settings. Print
  paths return before worker creation. The image API reuses the GGUF
  configuration used for validation. A stop detected between startup
  phases drops the loaded resources, including the optional checkpoint
  lease. Model opening itself is synchronous. The worker receives the same
  shutdown flag if the stop races its launch. Thread creation errors name
  the worker. The existing top-level invalid-option exit remains code 2.
* The worker owns device memory. Pending rolls back acquired buffers on
  allocation failure. Column scaling happens during allocation. The change
  adds no per-token dispatch, GPU synchronization, shader or parameter edit.
  The unbounded server channel is still behind request admission. A new
  producer must acquire the same admission permit before enqueueing work.
* The queue fixture substitutes 3 for 32 at one injection point and checks
  each UI route. The input channel and the visible wait list have different
  lifetimes. A profile test changes one park setting without mutating the
  next serving profile. A backend with a false or absent side capability
  returns before admission or backend access. No test switch enters the
  shipped CLI. The isolated 32,768 output-limit mutation reaches the published
  capability and fails the independent 262,144 vector.

## Removal and duplicate decisions

[Scanner output](../../../bench/results/H00-20261216/phase3/duplicates-b.json)
reports 23 exact and 71 normalized Rust candidates, previously 28 and 74.
Shaders remain 126 and 56. Python remains 10 and 5 since step 12.
The scanner now uses a single DOTALL match for multiline literals. The
unclosed-quote negative control previously caused unbounded backtracking.

| Group | Decision |
|---|---|
| Scratch 276, 141 and 79 tokens | One layout for both callers. The resident-only PLE window and MTP buffers precede HC. Test offsets and absent column buffers independently. |
| Server profile 261 and 128 | Delete the 81-line unreferenced server/src/ngram.rs. No module declaration, include, build dependency or release depfile named it. Keep profile and model::ngram. |
| Pair, split and draft recordings | Retain separate scheduling, barriers and state advancement. Compare cross-path traces before extracting more. |
| Model and vision errors | Retain independent public error types. Consolidating these would couple loader APIs. |
| Reference and quantization | Keep the CPU oracle independent of optimized paths. |
| Attention, GDN, MoE, PLE, checkpoint, step and prefill recordings | Similar dispatch sequences bind different kernels, buffers or ownership. Revisit per pipeline with the parity gate. |
| Shader and Python candidates | Keep independent kernel variants, formats and test controls. Identical fixtures in a scorer and its subject must not become one oracle. |
| Agent limits | budget owns windows, output and reserve. CLI, controls, tool schema, UI and admission use it. Server physical capacity remains independently checked. |
| Content digests | decision owns lowercase SHA-256 encoding. Routing exposes the existing helper to agent. Remove two direct sha2 dependencies and their lockfile edges. Replace 32 per-byte formatting calls with a single reserved string. |

The full change from step 12 includes 1,573 insertions and 835 deletions
before evidence and documentation. Most startup and opening logic moved.
Only the obsolete profile file, duplicated allocation sequence, duplicate
policy expressions and redundant hash/parse work count as removals.

F21 remains an inventory, without captured environment values. The scope
scan reports 110 environment, 178 unsafe, 82 write, 27 thread, 16 process
and nine network text matches in production. Review the [model inventory](../../../bench/results/H00-20261216/phase3/model-b.json)
for Qwen role markers, tokenizer IDs, GDN, sampling, Q8 and device assumptions.
Keep adapter extraction for the next phase. F22 stays opt-in. The earlier
Q8 padding discrepancy and changed generations require the KL gate and
a separate default decision. None of these tests changes its default.
