# Scope and coverage · state A

Step 02 of the [work list](../../../todo/2026-12-16-h00.md), recorded 2026-12-16 for
`e57b2b8`. File counts, lines and the places with side effects come from
[scope-a.json](../../../bench/results/H00-20261216/scope-a.json). Regenerate them for B and C with

```sh
python3 -B tools/harness/h00_scope.py COMMIT >scope.json
```

**Depth** says how far an area was looked at in this step: `read` means the named files were read,
`part` means only the named places, `scan` means text matches only. **`scan` areas count as not
reviewed.** Evidence marked *CI* ran publicly on a commit with the same content.

## Workspace crates

| Crate (production files / lines) | Entry and owner | Side effects found | Combinations with evidence | Depth | Gap, and the step that closes it |
|---|---|---|---|---|---|
| `agent` (92 / 18,234) | `agent::main` → `cli`. Detail below | Sessions, processes, loopback | Default, `native`, `blink`, `h20-demo`: clippy clean here | part | Modules below |
| `artifact` (2 / 226) | Private file publication for `agent`, `server` | Writes with rename, xattr marks, leases | SIGKILL and ENOSPC fixtures (integrity T08) | part | No test with a file system that lacks xattrs or leases. 07 |
| `benchrun` (10 / 1,388) | `bench-env`, `bench-endpoint` | Writes results and a hash cache in `~/.cache/amd-engine`, starts `sha256sum` and Git, loopback HTTP | CI build | scan | 12 |
| `cli` (3 / 306) | `crimson`: model inspection, `storage`, `doctor`, `cache` | Reads only. `cache clean --apply` deletes | `tools/integrity/fast.py` | read | T03 per command done in 05 |
| `decision` (5 / 615) | Controller and Blink encoder, one worker thread | Reads bundle and weights | `blink` clippy clean here | scan | Not built in CI (F13). 12, 24 |
| `engine` (111 / 24,683) | `Decoder`, `spec::Session` | GPU memory, 48 environment switches, no file writes | CI compiles `xtx-sparse`, `causal-prefill`, `independent-prefill`, `kernel-tuning`. `moe-trace`, `qsa-trace` clippy clean here | scan | 134 ignored tests need the card. 08, 14, 29 |
| `gguf` (6 / 1,063) | Read-only mapping, shard lookup | Reads, one prefetch thread | CI, real model tests return early without files | scan | T01. 05 |
| `gpu` (15 / 2,716) | Vulkan device, memory, dispatch. `build.rs` compiles every kernel | Build starts `glslangValidator`. The driver keeps its own shader cache | CI `blocking-wait`. `transfer-profile` clippy clean here | scan | 10 ignored tests. 08 |
| `model` (11 / 1,718) | Model discovery, layout check, n-gram table | Reads | CI, integrity T03 | scan | T01, T02. 05 |
| `quant` (2 / 267) | CPU decoding of quant formats | None | Comparison needs a local ggml library | scan | Independent reference, keep separate (Q04). 13 |
| `reference` (13 / 2,321) | CPU reference of the model | None | Parity tests return early without `refs/` | scan | Independent oracle, keep separate (Q04). 03 |
| `routing` (15 / 2,585) | Tool registry, BM25, Blink, `tool-routing` binary | One encoder thread | 12 unit tests, one was unstable (F12, fixed) | part | 11, 24 |
| `server` (47 / 8,687) | `startup::start_interruptible`, HTTP and native | Listener, round log, native checkpoint, GPU worker | HTTP fixtures in CI. `blink`, `transfer-profile` clippy clean here | part: `startup`, `args`, `rounds`, `api/health` | T16, T17, T22, T23. 08, 10, 14 |
| `template` (2 / 272) | Chat template | None | 13 cases against a reference server, skipped otherwise | scan | M03, M04. 18 |
| `tokenizer` (3 / 450) | Tokenizer, plus a generated Unicode table of 4,931 lines | None | 94 cases against llama.cpp, skipped otherwise | scan | M02. 18 |
| `vision` (6 / 735) | Projector metadata and image sizes | None | Skipped without `refs/vision` | scan | 23 |

`crates/build-version.rs` starts Git at build time and falls back to `unknown`.

## Agent modules

| Area | Files | Side effects | Depth | Test matrix |
|---|---|---|---|---|
| Entry and budgets | `lib.rs`, `controls.rs`, `help.txt` | Opens the session before the backend | read | T03, T04, T23, Q-T02, Q-T03 |
| Session and storage | `session.rs`, `session/*`, `storage.rs` | SQLite with WAL, objects, writer lock, cleanup | `session.rs`, `schema.rs`, `parts.rs`, `collection.rs`, `interactive.rs`, `storage.rs` read. `pins.rs`, `revisions.rs` part. Others scan | T11, T12, T18, Q-T05 |
| Turn loop | `runtime.rs`, `runtime/*`, `context.rs`, `context/*` | Tool threads, cancel file | scan | T14, T15, T21 |
| Backend | `backend.rs`, `backend/*`, `wire.rs`, `replay.rs` | Connects to 127.0.0.1 only | `backend.rs` read | T04, T16, T17 |
| Tools and workspace | `tools.rs`, `tools/*`, `workspace.rs`, `workspace/*`, `check.rs`, `check/*` | Git, `diff`, sandboxed checks, writes on apply | `check.rs`, `workspace.rs` part, `workspace/apply.rs` and `workspace/git.rs` read | T09, T10, T13 |
| Attachments, skills, MCP | `media.rs`, `document.py`, `skills.rs`, `mcp.rs`, `mcp/*` | Sandboxed parsers and servers without network, or loopback HTTP. Writes access rules | `media.rs`, `mcp/transport.rs`, `mcp/config.rs` read | T07, T08 |
| Terminal | `ui.rs`, `ui/*` | Raw mode, Git polling, editor process, preferences read | `input.rs`, `git.rs` read, `ui.rs` part | T14, T19, T20, Q-T04 |
| Live input (H20) | `live.rs`, `live/*` | Plan tables in the session database | read except `demo/*` | T24, E01–E56 |
| Tool routing | `route.rs`, `route/*` | Writes the list of withdrawn tools | scan | T07, M15 |
| Control and settings | `control.rs`, `control/*`, `events.rs`, `intent.rs` | Searches for a local model file on request | scan | T21, T23 |
| Swarm and experiments | `swarm.rs`, `swarm/*`, `experiments.rs`, `experiments/*` | Threads, cancel file | scan | T15, T18 |

**Network summary for `crimson` and `crimson-server`.** Every outgoing connection in their code
goes to IPv4 loopback. `bench-endpoint` connects to the URL it is given. The server listens on the address given with `--host`, by default 127.0.0.1, and has no
authentication. No code in them downloads, updates or reports anything. This was a static
result. [Step 05](side-effects.md) observed it with child processes and name lookups and found one
exception, Git in partial clones (F24, fixed).

## Everything outside the crates

| Area | Content | Side effects | In CI | Depth and gap |
|---|---|---|---|---|
| `kernels/` | 124 shaders, 50 includes | Compiled into `gpu` | Compiled | scan. Unused shaders unknown. 12 |
| Installer, autostart, updater | **None.** Setup is manual ([setup.md](../../setup.md)) | `tools/devcoredump-saver.service` is enabled by hand only | no | read, observed by T06 |
| Release | `tools/pack-xtx.sh`, `tools/publish/` | Bundle under `target/`. Publish rewrites and can push the public clone | no | read. Never run for H00. F25. 30 |
| CI | `.github/workflows/ci.yml` | Downloads glslang and crates | self | read. F12, F13, F14, F15 |
| `check.sh`, `tools/lint-lines.sh` | Local gate | None | Partly | read. F16 |
| `tools/cli` | PTY and loopback fixtures, card checks | Temporary projects | 8 of 16 files | `terminal.py`, `measure.py`, `interactive.py` read, others scan. `terminal.py` is the PTY of the [test environment](test-environment.md) |
| `tools/harness` | H11–H20 runners and tests | Some need the card, `runs/` or downloads made earlier | `test_cli -k test_retention_`, H20 set | scan. F15. 11 |
| `tools/integrity` | Offline, storage and card tests | strace, private HOME | `fast.py` | `README.md`, `fast.py`, `live.py` read. Reuse for 05–08 |
| `tools/tool-routing` | Routing evaluation and tests | Loopback | `run test --suite all` | scan. 24 |
| `tools/decision` | Training and evaluation | `setup.sh`, `common.py`, `external.py` **download** pinned files | no | scan. Run only by hand |
| `tools/multiagent`, `tools/tune` | Card runners with unit tests | Read card state | Unit tests | scan |
| `tools/rdna3` | Placement runs | Read card state | no | scan. F15 |
| Card scripts (`bench-*.sh`, `console-*.sh`, `vision/card-*.sh`, `tune.sh`) | Benchmarks | Clock service, stop and start of the local route | no | scan. Follow `bench/PROTOCOL.md` |
| `configs/`, `data/`, `bench/` | Catalogs, draft vocabulary, workloads | None | Embedded ones are built | scan |
| `spike/`, `research/probes` | Prototypes outside the workspace | Build needs ROCm | no | Excluded from Q01 production counts |
| `docs/`, `todo/`, `TODO*.md` | 33 documents under `docs/` | None | no | H12–H20 status, server, setup, terminal and retention parts read |

## H20 by function

H20 is merged and off by default: the client needs `AMD_H20_LIVE=explicit|rules|shadow` with `--tui` or
`--events`, the worker `AMD_H20_SIDE=1` with one Q8 text seat. The pin format is the exception.
It applies to every session (F05).

| Function | State in A | What exists | What is missing or failed |
|---|---|---|---|
| Pins with a stable prefix | present | `session/pins.rs`: IDs, revisions, revocation, events | Model obeyed 339 of 360 probes. FAIL |
| Pins through compaction and restart | present | Atomic head and pin revision check | E04 with simultaneous page retirement |
| `/btw` side answer | partial | `live/side.rs`, `decode/side.rs`, `jobs/side.rs` | Waiting tool 2,363 ms, 200 tokens cost 1,738 ms. FAIL (H20a, H20b). No run on the local card |
| Private budget and release | present | 2,048 and 4,096 limits, stepwise growth | E12, E26 combined faults |
| Time-sliced scheduler | present | 1, 4, 8 rounds per slice | Shared batch was never built |
| Status without the model | present | `Driver::status` from the journal | E24 for free answers |
| STOP and resume | present | Synchronous lock. `/live-resume` takes queue entries only | E08 with encoder timeout |
| Steer, correction | present | `live/control.rs`, stale calls dropped | Free text only, conditions are not checked by the harness |
| Append | partial | `live/plan.rs`: durable graph, insert before, withdraw | Edges mean "after success" only. No failure branch, no replace, no typed target (F17) |
| Git targets, test binding, reconciliation | demo only | `live/demo/*` behind `cli/h20-demo` | No product path. E37–E56 passed partly in this build (F17) |
| Queue | present | Independent plan steps | 256 steps per job, 32 in the terminal (F01) |
| Clarify | present | Default for unclear input | Does not keep the question open |
| Rule router | partial | `live/router.rs`, 309 of 310 known examples | No held-out set, plan position never reaches it (F18, H20c) |
| Blink or hybrid router | missing | Shadow display of rules only | E19 |
| Structured feedback to the main job | missing | Off | E28–E34, E36 |
| Side conversation history | present | Four pairs, 1,024 bytes | Limit is bytes, the contract says tokens |
| Paired benchmark | partial | Runner and strict scorer | 315 of 3,710 rows (H20d) |

Cases as recorded on the R9700 at state A: PASS for E03, E05, E06, E09, E13, E15, E18,
E20, E23, E25 and E37–E56. OPEN for E01, E02, E04, E07, E08, E10–E12, E14, E16, E17, E19, E21, E22,
E24 and E26–E36. State A had no RX 7900 XTX results. [Step 11](t24.md) records the local checks and remaining gaps.

There are no H00.5 contracts in the tree. `ModelAdapter` or a similar boundary does not exist yet.
