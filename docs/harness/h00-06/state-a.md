# Build state A · harness with H20, before H00.06 and H00.5

Recorded 2026-12-16 for step 01 of the [work list](../../../todo/2026-12-16-h00.md).
The "H00" rows in [progress.md](../progress.md) are an earlier phase with the same number.

## Identity

| Item | Value |
|---|---|
| Commit | `e57b2b817a605f2d5c871c787a743ba3d33a0843`, annotated tag `h00-a` |
| Source tree | `a0f867a754b31f97572398db82e48fae1894060b` |
| Branch at that time | `harness`, 97 commits ahead of `master` (`a2c86ac`) |
| Local differences | None. No modified, staged or untracked files, no stash, no submodules |
| H20 | Merged (`6f6cada`), live inference opt-in, [four findings open](../../../todo/2026-12-16-h20.md) |
| Public counterpart | `harness` at `c97647b`. The export of `h00-a` (publish rules applied, without `bench/results/` and `tools/publish/`) has the same files with the same content |
| Comparison point of the work list | Public `85d0351` is private `15c0d39`, also without a differing file. It is an ancestor of `h00-a`, 44 commits back |

Eight of the eleven files that appendix A cites by line changed between `15c0d39` and
`h00-a` (`agent/src/{lib,session,ui,backend,chat_actions}.rs`, `agent/src/ui/input.rs`,
`server/src/startup.rs`, `engine/src/spec/session.rs`). Locate findings there by symbol.
`ui/git.rs`, `server/src/args.rs` and `server/src/rounds.rs` are unchanged.

## Checkouts

| Path | Content | Rule |
|---|---|---|
| `~/AMD-Engine-h00` | Branch `feat/h00-harness`, started at `h00-a` | All H00.06 and H00.5 work |
| `~/AMD-Engine-h00-a` | Detached at `h00-a` | Reference builds and runs only, never edited |

`harness` is the branch of truth, not `master`. Before each phase, check whether it moved past
`h00-a` (`git log --oneline h00-a..harness`) and take new commits from there.

Not part of A: `research/quality-implementation-plan-20261213` (13 commits),
`research/xtx-json-stop-20261212` (1) and `pr4-anthropic` (1). Git finds no equivalent
patches for them in `harness`. They stay untouched.

## Rebuild

```sh
tools/harness/h00_build.sh ~/AMD-Engine-h00-a >report.jsonl
```

The script builds `cli` and `server` twice from an empty target directory, locked, offline and in a
network namespace without interfaces. Result for A: PASS. All six
hashes matched between the runs and also matched an earlier manual pair of builds. A pair of
runs took about 80 s. [Raw report](../../../bench/results/H00-20261216/build-a.jsonl).

| Configuration | `crimson` | `crimson-server` |
|---|---|---|
| default | `05b2ee16ac34` | `2709698a939e` |
| `cli/native` | `60189a683b39` | `2709698a939e` |
| `cli/native,cli/blink,server/blink` | `0fdd0316abad` | `63aa463df1b1` |

Toolchain: rustc and cargo 1.99.1 (pinned), glslang 16.6.0, Python 3.14.10, bubblewrap 0.13.1,
git 2.56.1, Linux 7.3.6, Mesa RADV 26.3.1. The machine table in `research/00` still names Mesa 26.2.7
and Linux 7.3.4. Both were updated on 2026-12-04 at 14:35, so nearly all engine measurements since then used
today's versions. For B and C compare with the [baseline](baseline.md) all the same.

## Inputs that are not in Git

| Input | Identity | Used by |
|---|---|---|
| `Qwen4-35B-A3B-UD-IQ4_XS-00001-of-00002.gguf` | 20,516,282,464 bytes, SHA-256 `9ac1d6d20765…` | engine, parity tests |
| `…-00002-of-00002.gguf` | 11,520,258,240 bytes, SHA-256 `419b93856e79…` | engine, parity tests |
| `Qwen4-35B-A3B-mmproj-BF16.gguf` | 902,822,144 bytes, SHA-256 `db3ccef72749…` | vision |
| `refs/` | 137 GB, not hashed | parity, vision and logit tests |
| `tools/tensor-dump/` binaries | built by `build.sh`, not hashed | tokenizer, PLE and CPU parity tests |
| `runs/decision/assets` | not hashed | Blink, harness and tool-routing runners |
| `~/llama.cpp-qwen4/build-ref` | not hashed | source of the reference dumps |

Both shard hashes come from the local hash cache, whose size and modification time still match
the files. The projector was hashed for this record.

**Gap for step 03.** Both new checkouts lack `refs/`, `runs/` and the `tensor-dump` binaries.
Several tests return early there with "absent, skipped" and Cargo reports them as `ok`.
A green `./check.sh` in these checkouts is therefore no evidence for CPU parity until the
inputs are linked read-only and the skips are counted.

**Gap for step 04.** A network namespace blocks connections, but names still resolved inside it
through the resolver's Unix socket. The offline tests (T04) have to observe name lookups
separately; a failed connection alone does not prove that no lookup left the machine.
Closed in step 04: the [observer](test-environment.md) reports and refuses lookups on that socket too.

## Not checked in step 01

No tests, GPU runs or model loads. Existing failures of A are recorded in step 03.
