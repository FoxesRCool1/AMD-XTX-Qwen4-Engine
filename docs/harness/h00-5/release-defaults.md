# Restricted release defaults

17 December 2026 · [H00 review](followup.md) · [Local observations](../../../bench/results/H00-20261216/release-defaults/)

**The default configuration passed the local checks.** This report covers the H00 working tree before integration. The two test archives carry the base revision. Use the recorded binary hashes to identify the tested files. The full release decision remains open.

## What starts by default

| Area | Default | Limits and explicit choices |
|---|---|---|
| Client | HTTP on 127.0.0.1 port 8090, adapter rendering, streaming and a single agent | The experimental agent is a separate subcommand. A previously selected worker can persist with its session. `--offline` restricts the agent to local status and model listing. |
| Workspace | Read-only snapshot. The model sees six read tools in the ordinary chat fixture. | Editing requires `--mode isolated-edit`. Applying edits to the project takes a separate command. Checks need `--check`. Project trust, external tools and engine control tools have separate permissions. |
| History | New sessions use format 7. Explicit migration, garbage collection and model switching preview changes. | Those commands require `--apply` to commit changes. Follow the [rollback instructions](../README.md#going-back-to-an-older-client) before changing client versions. |
| H16–H18 | Read-based editing, closing interrupted turns and expanded repository tools stay off. | `--edit-handles`, `--close-turns` and `--repo-tools` remain opt-in. Tool routing, broader direct intents, parallel reads, draft preparation and native checkpoints also stay off. |
| H19 | Retain snapshot verification, reuse of prepared copies, SQLite statement reuse and compact format 7 storage. | Interpreter preparation needs both `AMD_AGENT_PREPARE_PYTHON=1` and `--check python` on an eligible turn. Fresh checks still require dispatch. The [4K time target](h19-followup.md) remains open. |
| H20 and T24 | No live job, automatic feedback or automatic option selection. Regular questions about completed history remain available. | Leave `AMD_H20_LIVE`, `AMD_H20_SIDE`, `AMD_H20_LONG` and `AMD_H20_PIN_GUIDE` unset. [Live input](../h20.md) and server Side support are separate opt-ins. [T24](t24-restricted.md) covers isolation with automatic feedback disabled. |
| H20e | No automatic repair, commit, merge or push. The Git demo is absent. | [Restricted follow-ups](h20e-restricted.md) reject recognized unsupported requests and block external tools. Natural language hints cannot grant permissions. Parts 2–5 remain open. |
| Local 35B server | Numeric loopback, port 8090, one Q8 sequence, 131,072 positions, MTP depth 2. | Keep `AMD_SWARM` and `AMD_DECISION` unset. No paired scheduling, decision controller, projector or trace logs in the tested configuration. The [27B profile](README.md) was tested separately for text. |
| Compilation | No optional workspace features in the CLI and server build. The standard test pack uses polling. | The separately requested blocking pack adds only `gpu/blocking-wait`. Native, Blink, Git demo, tracing, tuning, sparse decode and causal or independent prefill remain outside both packs. |

The checks use a clean environment. A shell or service can supply opt-ins. Check the service environment as well as startup arguments. `agent doctor --json` exposes the native, Blink and demo build flags. Server `--print-config` reports numeric loopback status, port, server build features and the sources of the Side, Swarm and decision settings. Source names describe requested overrides. The resolved `h20_side` value accounts for eligibility.

## Observations

* [Standard](../../../bench/results/H00-20261216/release-defaults/standard.jsonl), [polling](../../../bench/results/H00-20261216/release-defaults/poll.jsonl) and [blocking](../../../bench/results/H00-20261216/release-defaults/blocking.jsonl) each passed the same 13 checks. No live plan was created with the client variable absent, `0` or `on`. The client rejected model requests for a check, patch, MCP call and Git push before any tool start. Server Side stayed off with `0` or `yes`. With `1` it was available for one Q8 text sequence and unavailable for two.
* The [build check](../../../tools/harness/h00_release_features.py) reads actual Cargo artifacts before packing. It rejected a separate demo build, the wrong wait policy and an incomplete stream. The [runtime probe](../../../tools/harness/h00_release_defaults.py) independently [refused the demo binary](../../../bench/results/H00-20261216/release-defaults/refusals.log). Both [polling](../../../bench/results/H00-20261216/release-defaults/poll.json) and [blocking](../../../bench/results/H00-20261216/release-defaults/blocking.json) test archives passed the file list, checksum, revision, path and test discovery checks.
* [Rust](../../../bench/results/H00-20261216/release-defaults/rust.log) passed 152 agent and 78 server tests. Two unrelated tests remained ignored. [Five H19 checks](../../../bench/results/H00-20261216/release-defaults/h19.log), [21 H20 tests](../../../bench/results/H00-20261216/release-defaults/h20.log), [43 status controls](../../../bench/results/H00-20261216/release-defaults/status.jsonl), [ten process cases](../../../bench/results/H00-20261216/release-defaults/live.jsonl), [H20e](../../../bench/results/H00-20261216/release-defaults/h20e.jsonl), [model switching](../../../bench/results/H00-20261216/release-defaults/switch.jsonl) and [M49 refusal](../../../bench/results/H00-20261216/release-defaults/m49.jsonl) passed.

These are host tests with scripted loopback responses and local model metadata. They do not measure GPU inference or establish quality. H12, F31 and the full H20 matrix remain open. Repeat the checks on the integrated candidate before final CI, XTX verification and publication.

## Repeat

Use Linux with a cached Rust toolchain, loopback and child-process tracing. Run from the repository root. CI can run the client check without weights. Supply the first local 35B shard for the server checks. The server reads metadata and exits before starting a worker.

```bash
set -eo pipefail
cargo build --offline --locked --release -p cli -p server --message-format=json-render-diagnostics |
  python3 -B tools/harness/h00_release_features.py
python3 -B tools/harness/h00_release_defaults.py target/release/crimson
python3 -B tools/harness/h00_release_defaults.py target/release/crimson \
  --server target/release/crimson-server --model "$MODEL"
cargo test --offline --locked --release -p agent -p server --lib
python3 -B tools/harness/test_h19_prepare.py -v
python3 -B -m unittest discover -s tools/harness -p 'test_h20*.py' -v
```

The Python preparation tests need Bubblewrap and user namespaces. CI marks them skipped when the sandbox probe fails. Each local run here used working isolation.
