# Checkpoint 3 · Initial acceptance of B (RC1)

16 December 2026 · [Work list](../../../todo/2026-12-16-h00.md) ·
[Architecture](architecture.md) · [Local evidence](../../../bench/results/H00-20261216/phase3/)

**Current decision for format 6** is in [step 16](step16.md). The measurements here cover RC1.

**Restricted checkpoint.** The reference under test is `8a77ee4` on
`feat/h00-harness`. Use the local tag `h00-b-rc1` for the refactoring baseline.
Keep the existing production defaults. Steps 13 and 14 have their regression
evidence. Step 15 made measurable progress with residual performance gaps.
Step 16 records the decision. There is no general product or adapter clearance.

The [step 15 follow-up](step15.md) covers the later format 6 candidate.
The figures below remain the RC1 baseline.

## Pin fidelity

The [seven revision cases](../../../bench/results/H00-20261216/phase3/revisions.jsonl)
now give seven exact raw responses, up from four. The [series](../../../bench/results/H00-20261216/phase3/oracle.jsonl)
gives 360 of 360, up from 332. At each input size of 4,096, 32,768 and
131,072 tokens the 20 independently restored requests passed in all six
stages. The first stage uses a fresh checkpoint. Each subsequent stage
adds a discardable turn and requires a real reduction through compaction.
All the stored answers have a normal stop. The comparison rejects tools,
truncation, missing answers and any different byte sequence.

This is the seed 11 regression set on the local 7900 XTX, Qwen4 35B A3B
UD-IQ4_XS, Q8 cache with 65,536 hot positions and a 262,144-token worker.
The script supplied repetitive synthetic assistant history. The model
generated the scored answers. No retries, answer injection or output repair.
The oracle now checks the entire latest active list, separately from any
reminder. We used the same set to select wording, so these results do not
estimate general accuracy on unseen tasks. The final CLI and server repeated the run after the last changes.
Both sets of 367 records match byte for byte, including input and output
digests. See [build hashes and test details](../../../bench/results/H00-20261216/phase3/checks.json).

A revision still produces a complete authoritative user snapshot. On an
unchanged revision a standalone 3–128 byte identifier containing letters
and numbers can retrieve matching entries using whole-token boundaries.
The prompt uses the original user priority. A single lookup among unrelated
pins gets a short reminder. Overlapping rules retain their order. A revoked
match alone brings back no old rule text. The 1,024-byte limit rejects the
whole excerpt on overflow. Stored messages, system prefix and tool authority
are unchanged. Existing frames retain their previous placement on replay.
General natural-language instructions still depend on the full snapshot.

A preliminary prompt before the request reduced accuracy. An appended
JSON reminder scored 3/7 on revisions and 111/120 at 4K. A single generic
conflict prompt recovered 7/7 but only 322/360. These variants were
rejected. All shipped prompts use only user-authored pins and current input.

## Host regression review

| Cases | Scope and evidence |
|---|---|
| T01–08 | [89 distinct host checks](../../../bench/results/H00-20261216/phase3/effects.jsonl), including observed offline build, wrong model, configuration, tools and trust. [Six superseded results](../../../bench/results/H00-20261216/phase3/superseded.jsonl) include five exact process-name assertions against a renamed binary and one print-plan check with an occupied GPU. T07 was repeated under the installed names and T03 with the device free. |
| T09–10 | [66 cases](../../../bench/results/H00-20261216/phase3/work.jsonl) cover external edits, failure and interruption during apply. |
| T11–12, T18 | [41 cases](../../../bench/results/H00-20261216/phase3/storeB.jsonl) include rebuilt v2, v3, v4 and v4-pins clients, read-only access, first write, copy, migration fault injection and cleanup. [Final writer check](../../../bench/results/H00-20261216/phase3/storeC.jsonl) repeats damage, collection and growth after cursor reuse. Power loss remains outside this process-kill test. |
| T13–17, T22 | [68 host checks](../../../bench/results/H00-20261216/phase3/runB.jsonl) cover output, stop, outage and long-running paths. The original [idle and card evidence](processes.md) is carried forward. |
| T19 | [19 before](../../../bench/results/H00-20261216/phase3/queue0.jsonl) and [19 after](../../../bench/results/H00-20261216/phase3/queueB.jsonl). The changed-limit fixture also exercises 3 in place of 32. |
| T20–21, T23 | [43 before](../../../bench/results/H00-20261216/phase3/status0.jsonl) and [43 after](../../../bench/results/H00-20261216/phase3/statusB.jsonl), including status without a model. |
| T24 | Carry forward [45 scoped passes, five open, six unsupported](../../../bench/results/H00-20261216/step11-followup/t24.jsonl). The pin and allocation runs do not establish positive feedback, validated review transfer or the missing combined cases E26–28 and E35–36. |

T09–10, T13–17, T19–23 and the first store pass used the intermediate
build after the entry-point and tag changes. Tests of the final checkout
are listed separately. Standalone checks did not change H12 reference
availability or overturn the [H16–18 evidence](regressions.md).
APPEND remains subject to successful completion of the parent job.

## Session cost and compatibility

The ext4 test uses the same question and answer 1,000 times, then a
separate session with one additional attachment each turn. The before
and after files are [growthA](../../../bench/results/H00-20261216/phase3/growthA.jsonl)
and [growthC](../../../bench/results/H00-20261216/phase3/growthC.jsonl).
These are the immediate predecessor and the cursor candidate, independent
of the older A tag. Windows end at turns 100 and 1,000 and contain 20
samples each. Build and other test activity overlapped some measurements.
Use the numbers for diagnosis only.

| Series | Before ms | After ms | Before allocated MB | After allocated MB |
|---|---:|---:|---:|---:|
| Short | 21.74 → 46.88 | 9.72 → 25.70 | 67.99 | 35.20 |
| Attachments | 16.85 → 65.52 | 14.36 → 51.60 | 93.91 | 48.83 |

A repeat with the final binary under concurrent CPU checks gave 13.28 →
51.45 ms for short turns and 30.13 → 73.66 ms with attachments. The
short-turn total was 44.8 seconds versus 37.0 before. The storage savings
repeat, but the timing data do not establish a speedup.

The running writer remembers a prefix digest, count and head for transient
events. A stable save rechecks every link, including the predecessor after
a changed JSON field order. Reads, restores and collection always verify
the original chain. Tree clones share immutable maps until a write.
The new object tag stores the complete device, inode and 32-byte digest
in 49 bytes. Existing text tags remain valid. A previous client can still
read format 5 and will conservatively keep unfamiliar marked files.
A [two-way test](../../../bench/results/H00-20261216/phase3/v5.jsonl)
created 20 messages with each version, compared recall through both
readers, then wrote a pin through the other version and read it back.

F31 misses 1.5×. F32 misses 3×. For short sessions 8,005 object files alone
require at least 32.79 MB at one 4 KiB block each. The entire logical session
is 6.33 MB. Shrinking the tag further cannot meet the target. An object
pack needs a versioned reader, backup, transactional collection and fault
injection in step 21. Do not remove ownership checks or rely on modification
times. A file belonging to a user can have a valid-looking digest name.

A separate [offline packing probe](../../../bench/results/H00-20261216/phase3/pack-probe.py)
read a private 1,000-turn session after closing the writer. It stored every
object byte for byte in a separate SQLite file and reopened it read-only.
All 8,005 full SHA-256 digests and contents matched. Including unchanged
session files, the estimated footprint fell from 35.20 to 7.43 MB, or
[1.18× logical data](../../../bench/results/H00-20261216/phase3/packing.json).
This excludes concurrent writers, migration copies, retention and crash
recovery. No production session has been converted.

## H19 on the local XTX

Use the [complete paired results](../../../bench/results/H00-20261216/phase3/h19.json).
The first sweep was discarded after the post-run guard reported another
active job. The complete comparison was restarted with the host suites
finished. Both guards use a fresh server, Q8, 131,072 context, 65,536 hot
positions and a prefill chunk of 1,024. The original A client and the B
native/Blink build use the same B worker over HTTP. The order alternates
by cell. Each client has five measured turns per cell, excluding setup.

| Input | Files | A outside % | B outside % | B write ratio | B maximum clock error % | Failed gates, either arm |
|---:|---:|---:|---:|---:|---:|---|
| 4,000 | 100 | 24.51 | 24.34 | 1.9807 | 0.30 | non_model |
| 4,000 | 5,000 | 40.21 | 38.74 | 1.9758 | 0.52 | non_model |
| 4,000 | 20,000 | 65.43 | 62.33 | 1.9769 | 2.27 | timeline, non_model |
| 32,000 | 100 | 26.68 | 25.51 | 1.9808 | 0.30 | none |
| 32,000 | 5,000 | 40.93 | 39.66 | 1.9783 | 0.50 | none |
| 32,000 | 20,000 | 65.28 | 62.04 | 1.9778 | 0.56 | none |
| 128,000 | 100 | 31.38 | 28.30 | 1.9853 | 0.25 | none |
| 128,000 | 5,000 | 43.36 | 39.66 | 1.9940 | 0.47 | none |
| 128,000 | 20,000 | 63.11 | 60.72 | 1.9823 | 0.53 | none |

All 90 warm turns completed the required check. Prompt, message, usage and
check digests match across each pair. The logical write ratio moved from
2.0521–2.0692 to 1.9758–1.9940. All nine cells meet the 2× limit. At 4K
all three sizes still miss the 10% time-outside-model target. For 100
files the B means per round include 16.44 ms for tool work and 9.32 ms
for persistence, compared with 89.35 ms of prefill and decode. Removing
all storage time alone cannot close that gap. At 20,000 files the highest
4K timeline discrepancies are 3.14% for A and 2.27% for B against 2%.
Treat the timing split in that pair as incomplete. The strict report
correctly exits 1. Preserve isolated checks, durability and live workspace
verification when revisiting tool startup and clock boundaries in step 29.

## Quality gates

| Gate | Decision and evidence |
|---|---|
| Q-T01 | Host builds include CLI alone, native, Blink, native with Blink, demo, server decision, Blink and transfer profiling, kernel diagnostics, independent, causal, sparse and tuning paths. The combined build cannot independently prove mutually overriding kernels. |
| Q-T02–03 | The same offline startup vectors passed on the saved pre-refactor CLI/server and the new pair. Duplicate, missing, conflicting and invalid flags retain exit code 2. A missing model path fails print-config. A valid offline status returns schema 1 and one index read. T02 and T03 exercise configuration on disk. |
| Q-T04 | Keyboard, palette, review, live and local actions use the earlier queue admission rule. The 0, 31, 32 and attempted 33 cases have independent PTY coverage. |
| Q-T05 | The four historical readers passed against the actual migration copies. The fault harness stopped the writer before and after each reached upgrade operation. |
| Q-T06 | In a detached checkout changing MAX_OUTPUT alone from 262,144 to 32,768 changed the capability response to [1, 32768]. The unmodified admission_vectors test rejected it against [1, 262144]. The original checkout passed. |
| Q-T07 | Startup cancellation before lookup, side backend without fork, lease cleanup, missing data, interrupted subprocesses and shutdown are tested. Delayed GPU fences combined with interrupted feedback remain outside this scope. |
| Q-T08 | [Native results](../../../bench/results/H00-20261216/phase3/native.jsonl) cover 4,095, 4,096 and 4,097, both fork orders, MTP rejection, growth and capped and uncapped pressure. All scored logit differences are zero. Refusal restores the active seat and releases pages. |
| Q-T09 | In separate fixtures an aliased target-specific engine → agent dependency was rejected, 400 lines passed and 401 failed. CI also runs the multiline scanner timeout and offline startup checks. |
| Q-T10 | Build from a detached checkout with an empty target directory, a populated offline Cargo cache and an isolated packaging HOME. Results below. |

The CPU reference and diagnostics run independently of the model answer
probes. No public workflow has run for these commits. The new CI steps are
in [.github/workflows/ci.yml](../../../.github/workflows/ci.yml).

All [38 commands](../../../bench/results/H00-20261216/phase3/host.jsonl)
in the fresh tree passed. Workspace results were 395 passed, three
skipped and 143 ignored. The native/Blink combination had 231 passed,
one skipped and two ignored. The skipped tests need drafter or comparison
server inputs. The separate harness discovery run passed 166 of 168,
with both shadow cases then passing using Blink and the existing diagnostic.
The [startup and boundary checks](../../../bench/results/H00-20261216/phase3/architecture.log)
and [H19 host tests](../../../bench/results/H00-20261216/phase3/h19-test.log)
each passed all five tests. Both [offline packages](../../../bench/results/H00-20261216/phase3/bundles.jsonl)
passed the member and launcher checks with 13 files per wait mode.
The detached checkout was clean afterwards.

### Comparing actual engine outputs

We also built the same [temporary diagnostic change](../../../bench/results/H00-20261216/phase3/logits.patch)
against the parent and candidate. For each of the 18 comparisons a
SHA-256 stream covers eight little-endian token IDs, row lengths and
248,320 little-endian f32 scores per step. The two 36-record outputs
matched byte for byte, including all [digests](../../../bench/results/H00-20261216/phase3/cross-build.json).
The temporary change touches the example and one development dependency.
The runtime releases do not contain this instrumentation.

### Repeat on the same host

Use new directories, a clean checkout and the existing offline inputs.
Run the host checks to completion before measuring the GPU. Keep temporary
homes, transcripts, model paths and raw logs outside the evidence directory.

```bash
set -eu
out=$(mktemp -d "$HOME/h00-b.XXXXXXXX")
inputs="$PWD/../AMD-Engine"
git worktree add --detach "$out/src" 8a77ee4
cd "$out/src"
test ! -e target
export CARGO_NET_OFFLINE=true
python3 -B tools/harness/h00_suite.py . "$out/host" --inputs "$inputs" \
  --only style,features,rust,build,integrity-fast,cli-interactive,h20-compaction,live-safety,build-routing,tool-routing,native-blink,h20-routes-hash,h20-scorer,cli-h20,h20-client,h20-order,h20-oracle,build-again
python3 -B tools/harness/test_h00_architecture.py -v
python3 -B -m unittest discover -s tools/harness
python3 -B tools/harness/h00_quality.py . >"$out/quality.json"
python3 -B tools/harness/h00_duplicates.py . >"$out/duplicates.json"
python3 -B tools/harness/h00_model.py . >"$out/model.json"
python3 -B tools/harness/h00_scope.py HEAD >"$out/scope.json"
cli=target/release/crimson
server=target/release/crimson-server
python3 -B tools/harness/h00_queue.py "$cli"
python3 -B tools/harness/h00_status.py "$cli" "$server"
python3 -B tools/harness/h00_work.py "$cli"
python3 -B tools/harness/h00_run.py "$cli" --only output,stop,outage,long
python3 -B tools/harness/h00_store.py "$cli" --only damage,cleanup,growth
```

For migration use the four historical clients in [session-store](session-store.md)
and pass their directory with `--old`. Run the [packaging commands](pruning.md#repeat)
for both wait modes. For the mutation use a different clean worktree, change
only MAX_OUTPUT in agent/src/budget.rs and run
`cargo test --locked --offline --release -p agent --lib admission_vectors`.
Expect the capability comparison to fail. Leave the actual checkout untouched.

For the XTX use the preflight and guard in [the earlier run](step11-followup.md#repeat).
With the guarded HTTP server on port 18971 run h20_revisions.py and
h20_oracle.py with `--port 18971 --seed 11` in a temporary home. Use
`--sizes 4096 32768 131072` for the series. Use the native guard with
`h20_logits --pressure --reject 4095 4096 4097`. For the cross-build
comparison apply the diagnostic patch separately to copies of 5e06ca1
and 8a77ee4, build the example offline with the additional dev dependency
and compare output for `4095 4096 4097` with the same guard. Use the
[H19 instructions](regressions.md#repeat) with the original A client,
the B native/Blink client and the default B worker.
