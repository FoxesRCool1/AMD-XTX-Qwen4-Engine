# Harness measurements · 15 December 2026

See the [phase matrix and resume instructions](progress.md) and
[installation guide](README.md).

Follow-ups cover [long decode](long-decode.md), [tool reuse](#tool-reuse-and-timeouts--follow-up),
[paired Swarm decoding](#paired-swarm-decoding), the [public coding comparison](#public-coding-comparison),
[H12 coding quality and handoff](h12.md), the [H13 failure census](#h13-failure-census),
[H14 repeatability](#h14-repeatability), [H15 paired checks](#h15-paired-checks),
[H16 read-based editing](h16.md), [H17 turn closing](h17.md),
[H18 repository tools](h18.md) and [H19 turn timing](h19.md).

## Development results

The [JSON report](measurements.json) includes a benchmark manifest, opaque
task and model hashes, application versions, seeds and raw numerical summaries.
Pairs of numbers in server measurements are reference then candidate.
Window pairs are HTTP then native. All results are development-only.

### Server baseline and adverse results

Ryzen 9 7950X, about 61.9 GiB RAM with roughly 50 GiB initially free,
7900 XTX 24 GiB with about 1.9 GiB in desktop use, RADV NAVI31 Mesa 26.3.1,
Rust 1.99.1. Qwen4 35B-A3B UD-IQ4_XS, bundled IQ4_NL host table,
December 7 MTP depth 2, Q8 KV, 131,072 tokens in a single slot, 2,048
prefill chunk, three parked entries and 4 GiB park budget. No configured
aggregate host cap. PLE was warmed but memlock failed. GPU clocks were
pinned high during the runs and restored afterward. No kernel changes.

Five seeds per workload on cold and warm prompts. The first matched
comparison, the reverse-order run against the rebuilt default server and
a confirmation of the same final executable all retained the reference
text hashes, token counts, cache counts, draft and accepted counts,
finish reasons and six-probe file. The last
two comparisons share one reference. Keep them separate.

| Cold decode median in tokens/s | Initial reference → candidate | Second reference → final | Second reference → same final rerun |
| --- | --- | --- | --- |
| Copy | 295.13 → 298.03 | 295.63 → 295.78 | 295.63 → 298.28 |
| Long | 326.33 → 329.72 | 328.97 → 313.01 | 328.97 → 323.81 |
| Reason | 299.50 → 307.04 | 307.12 → 300.62 | 307.12 → 306.79 |

**Performance gate failed.** The first screen was favorable on cold medians,
but warm long decode slipped from 330.67 to 330.37 and warm TTFT increased
from 10.19 to 10.43 ms. The next comparison flagged cold long decode down
4.85% and reason down 2.12%. Repeating the identical binary narrowed these
to 1.57% and 0.11%. Long TTFT was still 0.37% higher. The strict comparator
returned 1 on confirmation. Median throughput varies by seed and run.
Causality remains inconclusive. Keep the existing deployment and reprobe
on a controlled host before considering a release.

### One frozen external development task

The first preselected training task with seed 11, high effort, 180 seconds,
32 rounds, 8,192 generated tokens, 4,096 per call and a 6,000-byte tool cap.
The existing pilot Python client supplies A. Workspaces were fresh. Clean
and gold controls were checked before the run. The separate pinned SWE-Gym
grader at 242429c188fcfd06aad13fce9a54d450470bf0ac received the final diff
after the agent environment closed.

| Arm | Calls | Tools | Generated | Seconds before grading | Diff bytes | Result |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| A · archived Python client | 12 | 12 | 1,936 | 44.30 | 540 | resolved |
| B · frozen H04 HTTP | 10 | 10 | 1,919 | 29.77 | 540 | resolved |
| C · updated HTTP | 14 | 15 | 3,051 | 93.33 | 729 | resolved |
| D · updated native | 19 | 20 | 2,606 | 111.01 | 1,124 | resolved |

Each grade was valid with 40 tests and no regressions. All runs are of
**one task**. A used a different binary, prompt and tool descriptions.
B, C and D had 3, 7 and 5 nonzero tool exits, respectively. The later
clients spent time on failed commands and tool timeouts. Some CPU work
overlapped the repeats. The C and D measurements include different startup
costs. This short task never needed automatic compaction. These runs
establish feasibility only. They are excluded from training and give no
independent win rate. Separate time-only and token-only sweeps, a full
E/F task cohort and an OpenCode run are not available.

### Tool reuse and timeouts · follow-up

I reran the same development task on the local XTX with seed 11, high effort,
the original limits and the same grader. HTTP used the archived C server.
The first pass ran HTTP then native. The second pass used the final build in
reverse order after adding local snapshot cache handling. The task pipe
does not use that local cache.

| Run | Model calls | Tool executions | Exit 124 | Other nonzero exits | Generated tokens | Seconds before grading |
|---|---:|---:|---:|---:|---:|---:|
| Archived HTTP C | 14 | 15 | 2 | 5 | 3,051 | 93.33 |
| Archived native D | 19 | 20 | 1 | 4 | 2,606 | 111.01 |
| HTTP first | 10 | 10 | 0 | 1 | 1,706 | 28.55 |
| Native first | 12 | 12 | 0 | 3 | 1,848 | 30.67 |
| Native final | 11 | 12 | 0 | 3 | 2,081 | 30.92 |
| HTTP final | 18 | 18 | 0 | 4 | 2,601 | 33.91 |

All four new patches matched byte for byte. Each passed the grader with
40 tests and zero regressions. None triggered the duplicate guard. The
agent received new guidance on targeted tests and the adapter stopped
treating SIGPIPE on capped reads and searches as a failure. The original
records lack command arguments, so repeated timeout commands cannot be
inferred from their exit codes. The final HTTP run used three more tools
than C. These observations on one task cannot establish an overall speedup
or isolate the effect of any single change.

In a [scripted pipe test](../../tools/harness/test_cli.py), seven requests
caused five executions. One successful read was reused and one identical
timeout retry was skipped. A separate local test ran two checks for four
requests separated by an edit. Both checks produced distinct evidence.
See [reuse rules](README.md#repeated-requests). Private logs and frozen
clients are under `target/agent-prio2` in `http`, `native`, `native2` and
`http2`, with client files `cli` and `final` at the root.

### Context and model

In the long-context comparison, numeric prompts were followed by a short
question, a switch to an independent branch and a return. Each pair had
the same input and answer digest. One observation per condition. Cold
visible latency includes first load where applicable.

| Actual cold tokens | Cold visible ms, HTTP / native | Warm ms | Return ms |
| ---: | ---: | ---: | ---: |
| 3,837 | 2,440 / 2,395 | 67 / 69 | 69 / 68 |
| 31,838 | 6,285 / 6,072 | 90 / 65 | 82 / 82 |
| 127,839 | 25,481 / 24,890 | 72 / 70 | 126 / 122 |
| 249,839 | 50,613 / 50,281 | 75 / 74 | 131 / 132 |

Warm follow-ups processed 23 new tokens and returns processed 21.
Every measured restore reported retained=false. The source copy was
consumed. The 128K switch had a large outlier at 2,798 ms HTTP versus
288 ms native. A synthetic number is a mechanical check with no independent
coding quality score. Keep snapshots authoritative in SQLite.

### H09 native checkpoints and resources

The local XTX ran the pre-H09 CLI, the native candidate and the HTTP
candidate on the same 16 text requests each. All three produced identical
prompt-token digests, expected answers and usage, including cached counts.
Each depth starts from the same empty revision with a distinct document
identifier. A short follow-up stays on the same branch. The switch asks
an independent history for 42, then the original history must recall 712.
One Q8 slot, 262,144 context, 106,496 GPU ring, three parked entries,
4 GiB park budget, effort off and no disk checkpoint.

| Cold tokens | Cold visible ms | Follow-up ms | Switch ms | Return ms | Return cached |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 3,863 | 2,338 / 3,383 | 52 / 52 | 167 / 167 | 72 / 72 | 3,895 |
| 31,864 | 6,094 / 6,082 | 52 / 54 | 184 / 196 | 86 / 86 | 31,896 |
| 127,865 | 24,916 / 24,882 | 57 / 56 | 277 / 790 | 126 / 127 | 127,897 |
| 249,865 | 50,640 / 50,868 | 60 / 60 | 185 / 229 | 136 / 136 | 249,897 |

Pairs are HTTP / native, one observation per condition. Cold requests
reused zero tokens. Follow-ups evaluated 26 new tokens and returns 24.
All returns used a parked source with `retained=false`. Only the 250K
switch evicted an entry. Host cache buffers peaked at 11,775,207,424
bytes including transitions. The first cold request includes lazy loading.
The 4K cold and 128K switch measurements varied considerably. Some CPU
work overlapped these trials. **No speedup established. HTTP stays default.**

Two preliminary designs were excluded. The earlier prompt triggered
tool calls at 32K and exhausted the per-call limit. A second design
with shared filler let later depths reuse a checkpoint. The explicit
probe rejects any tool use or nonzero cached count on a cold request.

#### Restart from an exact prefix

Fresh native processes used independent copies of one closed SQLite
session with a 131,072-token context. The 31,864-token seed wrote a
470,107,240-byte checkpoint. On restart 31,863 tokens were reused and
30 were evaluated, including the last prompt token. Reading and verifying
the checkpoint and restoring it took 264 ms. Replacing it took 400 ms.
Peak host cache buffers during the hit were 536,563,200 bytes. All
cases answered 712 with zero tools.

| Case | Load | Cached | Fresh | First visible ms | Whole CLI s |
| --- | --- | ---: | ---: | ---: | ---: |
| Seed | missing | 0 | 31,864 | 7,937 | 9.256 |
| Exact prefix | hit | 31,863 | 30 | 2,239 | 3.576 |
| Flag omitted | disabled | 0 | 31,893 | 7,563 | 7.919 |
| One payload byte changed | invalid_payload | 0 | 31,893 | 8,215 | 9.543 |
| File removed | missing | 0 | 31,893 | 8,044 | 9.370 |
| Added pin | prefix_miss | 0 | 31,905 | 7,996 | 9.460 |
| Context changed to 262,144 | incompatible | 0 | 31,893 | 8,153 | 9.622 |

First visible time starts at completion submission. CLI time includes
startup, model hashing and shutdown. Hashing touches all mapped weights.
Peak RSS reached 31,515,088 KiB for the hit versus 11,524,556 KiB
with the flag omitted. RSS includes file-backed mappings. The local
host table could not be locked. Smaller RAM and GPU configurations,
other drivers, independent task quality and sustained performance remain
untested here.

The rebuilt CLI repeated these seven cases at 4K. The hit reused 3,862
tokens with 30 fresh. Whole CLI time was 3.187 s on the hit and 2.618 s
with the flag omitted. First visible times were 1,735 and 2,270 ms
respectively. Startup costs can outweigh the saved prefill. Two more
controls on this build ran the same follow-up on a fork and on a
two-slot worker. Both replayed all 3,892 tokens, returned 712 and left
the main checkpoint's inode and modification time unchanged.

The decoder test saved a nonuniform 8,703-token prefix mid-block, filled
the caches with unrelated data and imported 176,496,192 bytes. All
first-token logits matched bit for bit, as did 16 greedy tokens and
seven draft rounds on both full and forced 4,096-token rings. A bad
payload and insufficient staging budget left the worker usable. A first
budget fixture allowed reclamation of spare buffers and was corrected
to test refusal on an empty decoder.

The transport test used a real loopback socket and the in-process router
to verify assistant/tool ordering, call IDs and cancellation of a stalled
stream. The separate `swarm2` control admitted two 65,536-token windows
after the first role ran alone. A and B reported 176 shared windows
each. The regression check failed on the original code and passed after
integration and again at the end. The source project stayed unchanged.

#### H09 reproduction

The [development measurements](h09.json) record the local binary and model
hashes. The sweep used a build before the opt-in model fingerprint was
parallelized. The 32K restart and role control used the subsequent build.
Use fresh output directories and the local GPU guard. Save the original
CLI as `$H07` before rebuilding. The local copies for this run are
`target/h09/{h07,h09,server,checkpoint-cli}` and the raw records are
in `target/h09/{baseline,native3,http3,restart,short,role}`. The guard
hashes the installed CLI, so the baseline hash in the manifest comes
directly from the saved `h07` file selected by `HARNESS_CLI`.
Allow the card to release its mappings
between invocations. The restart driver runs the guard for each process.

```sh
cargo test --locked --offline --release -p agent -p cli
cargo test --locked --offline --release -p agent -p cli -p server --features cli/native,cli/blink
cargo test --locked --offline --release --lib -p engine
cargo build --locked --offline --release -p cli -p server --features cli/native,cli/blink
python3 -W error::ResourceWarning -m unittest discover -s tools/harness -v
x=tools/decision/xtx.sh
r=target/h09-repeat
mkdir -p "$r"
# Use the engine test executable printed by the engine test command.
PF_F16=1 bash "$x" native "$r/gpu" "$ENGINE_TEST" snapshot_roundtrip --ignored --nocapture
bash "$x" native "$r/native-guard" python3 tools/harness/window.py native "$r/native" --explicit
DECISION_CTX=262144 bash "$x" target/release/amd-engine-server "$r/http-guard" python3 tools/harness/window.py http "$r/http" --explicit
HARNESS_CLI="$H07" bash "$x" native "$r/h07-guard" python3 tools/harness/window.py native "$r/baseline" --explicit
python3 tools/harness/checkpoint.py compare "$r"/{baseline,native,http}/window.jsonl
python3 tools/harness/checkpoint.py restart "$r/restart"
python3 tools/harness/checkpoint.py restart "$r/short" --size 4000
bash "$x" native "$r/role-guard" python3 tools/harness/roles.py swarm2 "$r/role"
```

### H06 recovery and retention

The history follow-up after `936246a` used disposable local projects,
SQLite, replay and loopback fixtures. Each Rust run passed 9 agent unit
tests, 12 CLI agent tests and 2 CLI n-gram tests. Python discovery passed
19 CLI process tests and 7 benchmark tooling tests. Loopback sockets and
Bubblewrap user namespaces were available for the successful run.

```sh
cargo test --offline --locked -p agent -p cli
cargo test --locked --offline --release -p agent -p cli --features cli/native,cli/blink
cargo clippy --locked --offline -p agent -p cli --all-targets --all-features --no-deps -- -D warnings
cargo fmt --all --check
TMPDIR=$PWD/target/tmp python3 -W error::ResourceWarning -m unittest discover -s tools/harness -v
python3 tools/harness/retention.py target/release/amd-engine target/h06-replay --collect
```

The [history cases](../../tools/harness/history_cases.py) include a killed
check writer, v1 and v2 migration, stale merge selection, failed and
successful imports, competing readers and writers, missing read memos,
corrupt state and attachments, and repeated collection after a fork.
A failed import left the target code unchanged. A passing import kept
the target's separate edits and used a new test result on that branch.
Neither import changed the original checkout.

The last command needs a new destination. With twelve replayed reads and
`--keep 2`, the preview and applied counts matched. The object directory
went from 2,215,690 to 273,527 bytes. Of 29 retained objects, 25 had
multiple references. The run expired 14 completed revisions and removed
68 objects. A second preview found zero unused objects. Both archive
recall and restore from the pre-compaction revision returned the exact
28 original messages across separate processes. Counts exclude SQLite
and filesystem overhead. No live model or GPU state was used for H06.

### H07 reversible context compaction

The [five-cycle probe](../../tools/harness/compaction.py) placed one
unpinned decision in the middle of a long replayed assistant answer.
A failed file read, an image, a read-only pin and a fork followed. The
user corrected blue to green on the fork. Each cycle used two live
controls, an explicit `/compact`, then another live request. The last
request asked for the earlier codename. The long variant added 2,500
copies of a neutral word before the decision to exercise a warm checkpoint.

On the local RX 7900 XTX, the H06 client dropped the decision on rewrite
two and answered `UNKNOWN` at both lengths. The first H07 attempts kept
the decision visible but still answered `UNKNOWN`. Keeping the image
with its original user turn improved prefix reuse on the next turn but
did not resolve recall. A temporary, archive-verified quote beside an
explicit history question yielded `MAPLE-472` at both lengths. Reversing
the client order after fixing the single-image token offsets reproduced
both results. All 28 paired controls answered `712` again on the final
build. Each completed run checked the user history, pin,
image and full archive after every rewrite, then reopened both branches.
The quoted line was traced back to the exact original assistant message.

**Automatic pressure test.** On every third call, `--automatic` increased
the output reserve until the previous input plus 20 tokens would fit.
The next input exceeded that limit in all five cycles. The agent had to
shrink the prompt before generation. The server window stayed at 131,072.
Separate questions after cycle five checked the corrected color and the
codename. This exercises the admission policy with a deliberately large
reserve and a small prompt.

The first H06 run retried file inspection and exceeded its input budget.
Making the completed inspection explicit for both clients still left H06
unable to fit a new `list_files` result. H07 initially returned two wrong
long-case controls containing an excerpt marker. The fallback now keeps
short failure reports and tries to retain the latest answer when a spare
probe is available. The final H07 client answered all 30 controls with
`712`, then `green` and `MAPLE-472` in both cases. It issued no new tool
calls. H06 stopped during short cycle five and long cycle two. All 19
completed pairs matched. The remaining 11 controls and the two final
questions per length have no automatic baseline result.

**Cache measurements.** The common prefix compares
the rendered input immediately before and after each edit. The cache
columns come from the server on the adjacent live requests. Replayed
prefix equals the matching prefix on the next request minus tokens actually
reused. The last column counts evicted entries. Every H07 pre-edit
eviction count was zero.

H07 with automatic compaction

| Case | Cycle | Input before → after | Common prefix | Cached before → after | Replayed prefix after | Evictions after |
|---|---:|---:|---:|---:|---:|---:|
| Short | 1 | 2,644 → 1,833 | 654 | 2,590 → 0 | 654 | 0 |
| Short | 2 | 1,919 → 1,879 | 1,772 | 1,865 → 0 | 1,772 | 0 |
| Short | 3 | 1,965 → 1,935 | 1,843 | 1,911 → 0 | 1,843 | 0 |
| Short | 4 | 2,021 → 1,991 | 1,899 | 1,967 → 0 | 1,899 | 1 |
| Short | 5 | 2,077 → 2,047 | 1,955 | 2,023 → 0 | 1,955 | 1 |
| Long | 1 | 5,148 → 4,337 | 3,158 | 5,094 → 2,048 | 1,110 | 0 |
| Long | 2 | 4,423 → 4,383 | 4,276 | 4,369 → 2,048 | 2,228 | 1 |
| Long | 3 | 4,469 → 4,439 | 4,347 | 4,415 → 2,048 | 2,299 | 1 |
| Long | 4 | 4,525 → 4,495 | 4,403 | 4,471 → 2,048 | 2,355 | 1 |
| Long | 5 | 4,581 → 4,551 | 4,459 | 4,527 → 2,048 | 2,411 | 1 |

H07 with explicit `/compact`

| Case | Cycle | Input before → after | Common prefix | Cached before → after | Replayed prefix after | Evictions after |
|---|---:|---:|---:|---:|---:|---:|
| Short | 1 | 2,615 → 2,570 | 1,454 | 2,590 → 0 | 1,454 | 0 |
| Short | 2 | 2,649 → 1,883 | 654 | 2,624 → 0 | 654 | 0 |
| Short | 3 | 1,962 → 1,892 | 1,772 | 1,937 → 0 | 1,772 | 0 |
| Short | 4 | 1,971 → 1,941 | 1,885 | 1,946 → 0 | 1,885 | 1 |
| Short | 5 | 2,020 → 1,990 | 1,934 | 1,995 → 0 | 1,934 | 1 |
| Long | 1 | 5,119 → 5,074 | 3,958 | 5,094 → 2,048 | 1,910 | 0 |
| Long | 2 | 5,153 → 4,387 | 3,158 | 5,128 → 2,048 | 1,110 | 0 |
| Long | 3 | 4,466 → 4,396 | 4,276 | 4,441 → 2,048 | 2,228 | 1 |
| Long | 4 | 4,475 → 4,445 | 4,389 | 4,450 → 2,048 | 2,341 | 1 |
| Long | 5 | 4,524 → 4,494 | 4,438 | 4,499 → 2,048 | 2,390 | 1 |

H06 reused zero tokens before and after each completed short rewrite and
2,048 before and after each completed long rewrite. It reported one eviction on each
adjacent request. For H07 even the short case with zero evictions had
to process the matching prefix again. These forced edits can discard
substantial warm state for a small reduction. Automatic compaction may
defer such edits if the prompt fits. Its cost estimate uses observed
prefill time and one future full replay. This single fact tests recall
mechanics only. It establishes no general quality or speed improvement.

The [process cases](../../tools/harness/compaction_cases.py) also cover
oversized incoming output, failed tokenization, a competing head change,
protected input overflow and verifying an excerpt after collection.
Separate fixtures exercise five automatic reductions, incomplete tool
groups, diagnostics and the threshold boundaries. The H06 checks above
passed again with 27 tests per Rust build and 34 Python tests. The
retention replay restored all 28 messages after collection.

The baseline is a local copy of the pre-H07 release client, without a
separate commit. Final SHA-256 prefixes were `513041cb68b8` (H06),
`3566b6bfb269` (H07) and `39155a482a15` (server). Both clients used
the same single-slot Q8 server with 131,072 tokens, Qwen4 35B-A3B
UD-IQ4_XS, BF16 vision, effort off, seed 11 and 96 output tokens per call
outside the automatic pressure steps. All nine local GPU diagnostic logs
were empty. Clocks returned to auto.
Run with the local GPU safety checks and fresh output paths. Omit
`--reverse` for baseline first. The per-client JSON includes raw timing,
thinning, eviction and cache counters.

```sh
DECISION_VISION="$HOME/Downloads/Qwen4-35B-A3B-mmproj-BF16.gguf" \
  bash tools/decision/xtx.sh target/release/amd-engine-server target/h07/server8 \
  python3 tools/harness/compaction.py target/h07/h06 target/release/amd-engine \
  target/h07/live8 --automatic --reverse
DECISION_VISION="$HOME/Downloads/Qwen4-35B-A3B-mmproj-BF16.gguf" \
  bash tools/decision/xtx.sh target/release/amd-engine-server target/h07/server9 \
  python3 tools/harness/compaction.py target/h07/h06 target/release/amd-engine \
  target/h07/live9 --reverse
```

### Context retention probe

The replay puts an unpinned codename in an early assistant answer, then
reads twelve ranges of a synthetic file. After `/compact`, the native
model answers one question about the codename. Only the final question
uses live generation. Both versions started with 26,557 tokens on the
local RX 7900 XTX.

| Version | Tokens after compaction | Answers across two runs | Compaction time |
|---|---:|---|---|
| bc1668f | 9,556 | UNKNOWN twice | 6–7 ms |
| Prioritized groups | 680 | MAPLE-472 twice | 6 ms both times |

This case used 92.9% fewer tokens after compaction. It tests a single
fact and does not establish a general latency or coding-quality gain.
The probe also checks that `/recall compact` recovers the original message
list exactly. A separate CLI test exercises at least five automatic
compactions with a mock backend, then checks archive access after restart
and rejection of a modified archive.

Run the offline checks from the repository root with a fresh destination.

```sh
python3 tools/harness/retention.py target/release/amd-engine target/retention-replay
```

For live recall, follow the GPU protocol and run the probe through
`tools/decision/xtx.sh` with `--backend native`. Use `--baseline` for
the old binary, which lacks archive recall.

### Demo and role failures

With one slot and a native-capable build without Blink, both transports
produced the same isolated diff and passed unittest. The five follow-ups
left the check count at one. Asking the German test question changed every
tracked work counter by zero. The source of the pinned correction survived
restart. The original workspace stayed unchanged and the check was still
current after switching back. The two traces shared the first four prompt
hashes. Timing-dependent check records then changed the histories. Neither
the generated token totals nor all subsequent prompts matched.

| Demo | Wall s | Calls / tools | New prefill | Generated | Visible p50 / p95 ms |
| --- | ---: | --- | ---: | ---: | --- |
| HTTP | 3.33 | 10 / 6 | 2,042 | 299 | 50 / 167 |
| Native | 3.49 | 10 / 6 | 2,041 | 290 | 50 / 168 |

Visible time starts when sending a completion. There were only six replies
with text on each path. The nearest-rank p95 is the maximum. Forced
compaction went from 2,436 and 2,426 tokens to 996 each. The shared prefix
was 818 tokens. Vision was a separate run at 65,536 tokens. Repeated
attachment of one image produced a single entry and all 11 live requests
reported 1,050 image tokens through five rewrites.

The role control used 180 s, 8,192 generated tokens and 32 tool rounds
per workflow, effort off. The single agent took 4.63 s and 787 tokens.
Both first role trials were rejected because A edited tests. The two-slot
rejection included 54 paired decode rounds. Enforcing the role permission
before writing allowed red, green and final green checks at 9.91 and
8.89 s. A later serial run took 8.91 s. The two-slot repeat hit P's
round limit after C's successful check, leaving the proposed tree out of
main. The final decision now receives the unused global balance after
all prior roles finish. The next serial and two-slot runs passed the three
checks with 1,641 and 1,475 generated tokens. These last two functional
reruns overlapped CPU parity tests. They took 11.07 and 12.33 s, with
zero paired rounds in both. All failed trials remain in the JSON report.
No successful trial demonstrated simultaneous decode or a speed advantage.
The existing [Swarm evidence](../../research/2026-12-13-swarm-xtx.md)
also keeps S4 to S6 closed.

### Paired Swarm decoding

The original role screen counted each paired GPU window twice, once in each
request. The new `shared_windows` field counts completed windows once and
requires matching A and B totals. Queue overlap and prefill alone count zero.
The existing `pair_rounds` field remains the sum of per-request counts.

On the local XTX, the original 256-token threshold let short responses
finish before their sibling could prefill. The updated `swarm2` path lets
a sibling prefill up to 2,048 remaining prompt tokens earlier, retaining
the usual 12-round interval between chunks. This does not change solo
requests, admission order, sampling, cache identity or chunk boundaries.

I ran the same native binary with two sequences, 8,192 generated tokens
available, 32 tool rounds, effort off and the original add-function fixture.
The control set `DUO_LONG=256`. The sibling runs left it unset.

| Run order | Schedule | Shared windows | Model calls | Generated | Seconds |
|---|---|---:|---:|---:|---:|
| 1 | Sibling | 176 | 14 | 1,794 | 9.538 |
| 2 | Control | 95 | 14 | 1,794 | 9.540 |
| 3 | Control | 95 | 14 | 1,794 | 9.627 |
| 4 | Sibling | 176 | 14 | 1,794 | 9.710 |

All four runs returned identical diffs and final answers. Each independent
test failed on the original code and passed after integration and final
verification. The original workspace stayed unchanged. **No wall-time
speedup was established.** Paired windows use one draft per lane. The
two roles needed more rounds when paired. The second comparison also
overlapped part of a CPU build. Keep the workflow opt-in.

The separate XTX `two_agents_equal_solo` test compared nine pairs, including
a short sibling case with 69 shared windows. All 18 first-token logit
vectors matched bit for bit and all generated tokens and stop flags matched.
The first response can arrive later when its sibling prefills early.

One earlier trial reached 176 shared windows but the maintainer returned
a document call instead of approving. The tree was rejected. The review
prompt now includes the check commands, exits, validity, pass flags and
log tails. Full evidence including artifact hashes stays in the audit log.
Both approvals are still mandatory. Private logs are in
`target/swarm-prio3` under `new1`, `old1`, `old2`, `new2` and `duo.log`.
Run the role command below with `swarm2` and a fresh directory per trial.

### H10 independent checks and corrections

The four roles passed the bug and feature controls on the local XTX.
On these two small tasks the single agent finished first. Keep both
role modes opt-in. The [development manifest](h10.json) includes the
rejections, build hashes, snapshot and diff hashes, answers as hashes,
fresh and generated tokens and actual shared GPU windows. One observation
per final condition. These checks say little about the value of more
review on complex projects.

Each process ran a fresh native CLI on a disposable Python project with
seed 11, effort off, 180 seconds, 8,192 generated tokens and 32 tool
rounds total. The single and serial modes had one 131,072-token slot.
The paired mode had two 65,536-token slots. Q8 KV and three parked
entries were common to all six final trials. Wall time includes process
startup and checks. The bug was subtraction in an addition function.
The feature was absolute difference with unchanged addition.

| Task | Mode | Seconds | Generated | Fresh | Shared windows |
| --- | --- | ---: | ---: | ---: | ---: |
| Bug | Single | 3.713 | 449 | 1,787 | 0 |
| Bug | Four roles serial | 9.994 | 1,941 | 9,263 | 0 |
| Bug | Four roles paired | 9.906 | 1,941 | 9,263 | 176 |
| Feature | Single | 4.228 | 626 | 2,156 | 0 |
| Feature | Four roles serial | 10.839 | 2,122 | 9,116 | 0 |
| Feature | Four roles paired | 10.638 | 2,122 | 9,116 | 172 |

The pre-H10 bug controls took 3.657, 9.713 and 9.447 seconds respectively.
All three final bug diffs and snapshot hashes matched their own baseline.
Answer wording changed. On each task the two final four-role modes
matched on answer and diff hashes and token counts. The single agent
used different code and tests. The original source stayed unchanged.
All four successful role conditions saw a failing baseline, a passing
integration check and a passing final check. The new function was absent
on the feature baseline. A separate scripted case accepted a valid green
baseline for a feature. Checks are internal, with no external grade.

**Failure cases and changes.** In both first bug trials C searched for
literal contract text until the tool limit. The host rejected both
candidates after passing integration checks. C now receives the full
contract and diff with a request to check behavior and seek only missing
context. The serial and paired reruns passed. In the first feature run B
tried to edit production code twice. Both edits were denied and the role
ran out of rounds. Its instruction now makes explicit that A works from
a different snapshot and that the host runs the test. The limits and
permissions stayed the same.

**Parent eviction.** The bug controls normally restored 1,481 tokens
with `retained=false` and evaluated 1,530 fresh tokens. With `--park 1`
the worker reported three evictions across the serial workflow. P replayed
all 3,011 tokens on return and produced the same verified tree. Wording
and generated counts differed. The feature controls restored 1,574
tokens and evaluated 1,213. Parent metrics use the first reply after C,
so any subsequent tool calls cannot hide a miss.

**Fault tests.** The CLI suite uses a scripted loopback model, real
SQLite sessions and isolated Python checks. Cases cover A's timeout,
two independent reads of the same version, an unrelated failing test,
a counterexample that still fails on the candidate, skipped tests, C's
veto, a changed checkout and a patch after a successful review. A user
correction during the final check advanced the branch atomically, kept
the old tree, pinned the new instruction and prevented stale publication.
The test also rejected a different workflow ID. Case-level matching
uses ordinary verbose unittest output. Node and Make checks remain at
suite granularity. No general scheduler, speed or quality gain is claimed.

#### H10 reproduction

Preserve the pre-change binary before rebuilding. The local copies for
this run are in `target/h10`. The `before-*` directories used `h09`,
`after-*` used `candidate`, `review-*` used `review-cli`, and `checked-*`,
`evict` and `feature` used `checked-cli`. Both `final-*` and `feature-*`
used `final-cli`. All 20 diagnostic logs were empty. The guard restored
automatic clocks. The n-gram table could not be locked. Some intermediate
runs overlapped CPU work. Use fresh destinations and let the card release
its mappings between guarded runs.

```sh
cargo test --release --locked --offline -p agent -p cli
cargo test --release --locked --offline -p agent -p cli --features cli/native,cli/blink
cargo build --release --locked --offline -p cli --features cli/native,cli/blink
python3 -W error::ResourceWarning -m unittest discover -s tools/harness -v
x=tools/decision/xtx.sh
r=target/h10-repeat
for mode in swarm2 swarm run; do
    bash "$x" native "$r/feature-$mode-guard" python3 tools/harness/roles.py "$mode" "$r/feature-$mode" --feature
    sleep 5
    bash "$x" native "$r/final-$mode-guard" python3 tools/harness/roles.py "$mode" "$r/final-$mode"
    sleep 5
done
bash "$x" native "$r/evict-guard" python3 tools/harness/roles.py swarm "$r/evict" --park 1
```

### Controller and independent evaluation

The [H11 follow-up](h11.md) records the controller, the independent
draft and read switches and the paired native development recheck.
[H12](h12.md) compares seven configurations under two budgets and
rechecks the four affected by an editor bug. Its independent evaluation
is blocked. This section retains the original pilot and first smoke results.

Reused the real, fixed SWE-Gym development pilot. The audit counted 180
planned trials, 165 valid grades, one invalid and 14 pending. The pilot
included two seeds in each of off, low and high. Repository groups and
seeds stayed together. Broken controls, lost patch captures and an invalid
grader remain accounted for in the [original pilot report](../decision/results.md).
No missing grade was imputed or rerun. No user chats, demos or holdouts
were training inputs.

Retraining used **113 valid training observations on 19 tasks in four
groups** for verified completion and upstream resolution. N-grams, linear
Blink and MLP were fitted using the existing feature export. A fresh encoder
check over ten inputs gave maximum absolute error 3.282e-8 and minimum
cosine 0.99999999971. Six complete validation pairs across two groups
gave fixed high and Blink linear 2/6 each, zero paired wins and losses and
133.04 s capped mean. There are too few groups for a useful interval.
Five replay proposals were high and zero applied. See the JSON for
router latency percentiles, RSS, CPU time and 1/2-thread measurements.

The live native draft smoke discarded a changed private draft, prepared
645 tokens, reused 644, read two files and returned 7. A single high
proposal was logged without changing the request. This checks mechanics.
Draft preparation has no keystroke-level interruption or performance
claim. The model requires one private sample per warm-up.

A further paired native smoke used the same CLI digest, the same single
training task, the same image, 180 s and 8,192 generated tokens. Both arms
used the engine default, seed 11, fresh state and weight hashing. The fixed
run took 77.34 s, made 24 model calls and 25 tool calls and generated 4,276 tokens.
The shadow run took 49.66 s, made 10 model calls and 11 tool calls and generated 2,266
tokens. One high proposal was recorded and no action was changed. Both
resolved 40 tests with no regressions. Their patches differed, 2,039 versus
540 bytes. The time difference cannot be attributed to the controller.
This is a live integration check on training data. Neither enforcement nor
generalization is established.

**Blind evaluation · not_run.** Use the [operator runbook](../decision/operator.md)
only from an independent environment. The site must freeze a single
reference and candidate and verify isolation, private task selection and
the real evaluators before dispatch. The development checkout has no
reviewed site runner, private cohort or approval. No individual private
data were inspected. Human DE/EN ratings, independent success, instruction
omissions, unsupported claims and full per-job CPU/GPU peaks are unknown.

### Controller training follow-up

The local RX 7900 XTX ran seed 47 on the first frozen training task in
each repository with the pilot server and original limits. All 12 new
grades were valid. Each cell gives upstream resolutions and strict
completions, in that order, for one attempt.

| Repository | Off | Low | High |
|---|---:|---:|---:|
| Moto | 1 / 1 | 1 / 1 | 1 / 1 |
| Hydra | 0 / 0 | 0 / 0 | 0 / 0 |
| Mypy | 0 / 0 | 0 / 0 | 1 / 0 |
| Dask | 1 / 0 | 1 / 1 | 1 / 1 |

Seven patches resolved the required tests. Five runs also completed
the agent response. Mypy high and Dask off hit the round limit. Dask's
positive control and the three attempts returned a nonzero test exit.
The pinned grader classified the required tests as resolved with zero
regressions for those attempts.

The [expanded fit](#additional-training-seed) preserved all 165 original
valid grades across splits. Of 192 planned jobs, 177 were valid, one
invalid and 14 pending. Training observations rose from 113 to 125 on
the same 19 tasks in four repositories. Both targets were refitted for
n-gram, Blink linear and MLP. On the six complete validation pairs,
each primary model still chose high six times and succeeded twice.
Blink linear Brier loss changed from 0.168735 to 0.168679. The two
validation repositories provide insufficient evidence of improvement.
Shadow replay proposed high on five tasks and applied zero changes.
The bundle remains diagnostic.

### Public coding comparison

The original Python decision agent and the Rust harness each received
the same 20 Python tasks. The comparison covers both clients' system
prompts, tool descriptions and execution loops. Both used the same
Qwen4 HTTP server on the local RX 7900 XTX at fixed high effort.
No learned routing was applied. The scores are separate from SWE-Gym
training and validation.

| Sample | Python tests passed | Rust tests passed | Python passed and finished | Rust passed and finished |
|---|---:|---:|---:|---:|
| HumanEval | 9/10 | 10/10 | 8/10 | 10/10 |
| Sanitized MBPP | 8/10 | 9/10 | 8/10 | 9/10 |
| Total | 17/20 | 19/20 | 16/20 | 19/20 |

Rust passed two tasks that Python missed and lost none. Seventeen
tasks passed in both arms. One failed in both. With only two discordant
pairs, the two-sided exact McNemar p-value is 0.50. This sample provides
insufficient evidence for a general quality improvement. Requiring a
completed response as well as a passing file gives three wins and zero
losses. The Python agent exhausted the token budget twice, once after
writing a passing file. The Rust agent completed all 20 responses.

The Python agent missed lowercase vowels after swapping case on one
encoding task and transposed the inputs in an elementwise tuple maximum.
Both agents included each number itself in its divisor sum. The MBPP
tests expect distinct primes to have equal sums, consistent with using
proper divisors. The prompt leaves that distinction unclear. The score
retains the original tests and the shared failure.

Within each dataset, sort the SHA-256 hashes of `suite:task_id` using
`humaneval` or `mbpp` as the suite name. Select the lowest ten.
HumanEval supplies the function stub and docstring. Sanitized MBPP
supplies a description and the first assertion as an example. Grading
uses the upstream HumanEval check or all MBPP assertions, including the
example. These are small public samples with possible pretraining overlap.
They cannot establish performance on private repository tasks.

Each arm had seed 11, 60 seconds, 12 tool rounds, 3,072 generated tokens,
2,048 tokens per call and a 6,000-byte tool output cap. The driver
unloaded the server session before each attempt. Each agent worked in a
fresh offline container with an empty `solution.py`. After generation
finished for both suites, separate offline containers ran the submitted
files with a five-second test limit. All 20 reference solutions passed
and all empty controls failed. No model received test verdicts.

The original plan digest was
`49c38fffb929a0747f41780b2fd60167d5619462eb0c0a4c1f699cb1403b4cec`.
The server refused loads 18, 23 and 29 before generation because the
reported device memory budget was insufficient. After the third refusal,
the driver stopped. The revised runner waits for two seconds of VRAM
usage below 3 GiB after unload and checks that the model loaded.
The client, server, prompts, tests, budgets and selected tasks were
unchanged. Both sets of controls ran again. The recovery retained
all 26 generated submissions byte for byte, including one truncated
response. It generated the remaining 14 submissions in frozen order.
One MBPP pair therefore ran Python first instead of Rust first.
The two original zero-generation error records remain in
`target/quality-prio6/paired`. The final run, migration record and
[aggregate report](quality.json) use `target/quality-prio6/completed`
and the second wrapper log directory `target/quality-prio6/server2`.

## H13 failure census

15 December 2026 · [Tables by arm, tool and ending](h13.md) · [Counts by arm and budget](h13.json)

**118 of 412 user turns ended without a final answer.** Of 154 runs
whose submitted work passed an external grader, 18 ended without an
answer. Ten hit the round limit, five exhausted the global token allowance,
one timed out, one hit the response length limit and one stopped after
repeated failures. The 18 include 13 training pilot runs, two additional
training runs at seed 47, one public Python run and two H12 rechecks.
This is a count of historical runs across different clients, budgets and
tasks. Repetitions and mechanics demos remain in the census.

### Baselines for H16–H18

| Arm | Failed tools | Rounds with failures | No final answer | Resolved without answer |
|---|---:|---:|---:|---:|
| H04 B on the development task | 3/10 | 3 | 0/1 | 0 |
| HTTP C on that task | 7/15 | 6–7 | 0/1 | 0 |
| Native D on that task | 5/20 | 4–5 | 0/1 | 0 |
| H12 original C | 66/100 | 66 | 8/8 | 0 |
| H12 corrected C | 22/75 | 21 | 1/8 | 1 |
| H12 corrected D | 20/67 | 19 | 1/8 | 1 |
| H12 corrected E | 4/38 | 4 | 8/8 | 0 |
| H12 corrected F | 13/60 | 13 | 0/8 | 0 |

* **H16.** The original C had 35 version conflicts and 27 match errors
  in 70 edits. Four checks also exited with code 1. This corrects the
  initial count of zero errors outside edits, which only counted tool
  error fields. In the [recheck](h12.md#editor-recheck), 18 of 45 edits
  failed in C (40.0%) and 15 of 38 in D (39.5%). All were version
  conflicts. C also had four nonzero checks.
* **H17.** Both C and D finished all four time-limited tasks after
  the fix. At 4,096 tokens, both returned passing files on the same
  unfinished task. On the additional training seed, one high and
  one off run reached the round limit with passing patches. The
  [training follow-up](#controller-training-follow-up) describes both.
* **H18.** All 300 local `read_range` executions succeeded and 39
  additional reads used cached results. The task pipe and Python
  clients recorded 66 nonzero exits in 306 `read` calls. The shared
  `search` name accounts for 91 nonzero exits in 353 executions.
  An exit can mean no matches or a closed output pipe. Counts alone
  cannot establish how useful a result was.

### Coverage and counting rules

The [source readers](../../tools/harness/census_records.py) use frozen
training allocations from `runs/decision/{pilot,harness-seed47}` and
development records from `target/{harness-ref,agent-prio2,quality-prio6/completed,h10,h11,h12}`.
Only training job paths are opened under the pilot plans. No calibration,
validation, live or private results enter the tables. The readers check
plan seals, submission hashes, job identities and public grade joins.
The same H12 attempt has one row even when both SQLite and JSON exist.
The earlier partial public directory is excluded to avoid counting the
migrated jobs twice.

There were **322 started runs**. Six planned pilot jobs had no execution.
One additional H12 snapshot predated any model request. All seven appear
as `unstarted`. The one invalid pilot grade still contributes tools and
a turn. Only the 264 valid external grades enter the resolution totals.
The 126 internal Swarm turns are separate from user turns. Of these,
107 finished and 19 were open when the workflow was rejected. A rejected
workflow counts as one unsuccessful user turn even if a role finished.

The [history reader](../../tools/harness/census_history.py) paired all
977 starts with ends using branch and call ID in 122 databases. It checked
the tool and reuse counters in the hashed state at each step, including
work later discarded by rejected workflows. It counted each reply with
a failed tool once, even if several calls failed. Separate host checks
and 50 cached reuses are excluded from executed calls. A nonzero exit
counts even for an intentional failing test. Exit 124 is classified as
a timeout. Other exits retain their original meaning, including historical
141 results. Argument errors before a tool starts only affect the turn.

There were **896 failures in 4,334 classified executions**. Another 77
executions in the H12 A, B and C-pipe arms retained counts alone.
Failure shares for those arms are unknown. Counting the 77 as all
successful or all failed bounds the overall rate at 20.3–22.1%.
All 22 older `truncated_or_empty` results exactly matched their frozen
global token limits. The report keeps length errors with missing final
usage separate.

For flat job logs the reader calculates the minimum and maximum
number of affected rounds over consecutive partitions of the recorded
tool sequence. Every response before the last used at least one tool.
The Python adapter allowed at most 16 calls per reply. A timeout or
bad argument can interrupt the last batch. Across classified executions,
**798–894 rounds** had at least one failed call. This range describes
missing round boundaries. It does not estimate statistical uncertainty.
The per-arm table groups repeated builds of the same experiment and
shows both H12 budgets separately as well as combined.

### H13 reproduction

Keep the original ignored inputs. The [reader](../../tools/harness/census.py)
uses the Python standard library. The baseline CLI was copied before
implementation. The first test run found the missing census module.
Early fixtures exposed an unchecked counter on reply events and a denied
file extension in the replay. The first aggregate bound also missed a
forced batch boundary between two failures. The corrected calculation
matches exhaustive enumeration for sequences up to six calls. Tests
also cover three hand-labelled histories, interleaved roles, a corrupted
counter, a missing tool end, training selection and recovery from an
unmodified write-ahead log.

The two report formats matched byte for byte under both Python hash
seeds. The offline workspace passed 272 tests with 127 ignored.
The separate agent and CLI suites passed 33 default and 36 native/Blink
tests. All 64 harness tests passed, including nine census tests.
No new inference runs were needed.

```bash
set -euo pipefail
mkdir -p target/h13 target/tmp
cp -n target/release/amd-engine target/h13/before-cli
export TMPDIR="$PWD/target/tmp" HARNESS_CLI="$PWD/target/h13/before-cli"
python3 -m unittest tools.harness.test_cli.TestAgent.test_fill_empty_file_once_with_current_version
python3 -W error::ResourceWarning -m unittest tools.harness.test_census -v
for seed in 13 47; do
    export PYTHONHASHSEED=$seed
    python3 tools/harness/census.py | cmp - docs/harness/h13.json
    python3 tools/harness/census.py --markdown | cmp - docs/harness/h13.md
done
export CARGO_NET_OFFLINE=true
./check.sh --offline --locked
cargo test --release --locked -p agent -p cli
cargo test --release --locked -p agent -p cli --features cli/native,cli/blink
export HARNESS_CLI="$PWD/target/h12/fixed/final-cli"
export HARNESS_DIAGNOSTIC="$PWD/runs/decision/harness-h11/diagnostic"
python3 -W error::ResourceWarning -m unittest discover -s tools/harness
ruff check tools/harness/{census,census_history,census_records,test_census}.py
tools/lint-lines.sh
```

## H14 repeatability

15 December 2026 · [Design, results and commands](h14.md) · [Measured counts](h14.json)

**Passed.** On the local XTX, the demo and four H12 tasks each produced
one prompt sequence in six runs with the switch, compared with six
different sequences per task on the baseline. All 246 prompts in the
changed arm matched their corresponding positions across three HTTP and
three native runs. Visible assistant responses, tool calls, usage, trees
and check outcomes also matched. The evidence retained all 48 original
check timestamps. Both arms passed 24/24 external file grades.
MBPP 2 took 11 calls with the switch and 7–9 on the baseline. This
comparison establishes repeatability for these tasks only.

All 60 trials finished without a time exclusion. A host interruption
after trial 47 left clocks high. After restoring automatic clocks and
checking the kernel log, the runner [verified and continued](h14.md#interruption-in-the-recorded-run)
the original schedule. No trial was repeated. All seven GPU diagnostic
logs were clean and clocks finished on automatic.

The two process tests exposed timing in local checks and task pipe
metadata. With `--stable-tool-results`, each replay produced identical
request hashes and serialized messages despite different runtimes.
Changing the actual pipe output still changed the following prompt.
The original timings, IDs and raw log hashes remain available in the
evidence. The switch is off by default.

The full workspace passed 273 tests with 127 ignored. Separate runs
passed 34 default and 37 native/Blink agent and CLI tests, plus 72
harness tests. The loopback timeout fixture logged a broken pipe when
its delayed response reached the closed client. The timeout and recovery
assertions passed. The H12 and H13 reports still reproduced byte for byte.

## H15 paired checks

15 December 2026 · [Commands, methods and attempts](h15.md) ·
[Timing](h15-speed.json) · [First complete agent comparison](h15-agent.json)

The strict XTX comparison requested a recheck on 6/6 same-build pairs
with matching outputs. The new development gate took four independent
cold runs for calibration, then accepted 5/5 fresh same-build comparisons.
It flagged speculation off in 5/5 blocks. All 75 decode observations
with speculation off crossed their adverse thresholds. No time to
first token flagged and all 285 cold outputs matched by prompt and seed.
The release check is unchanged. This test demonstrates detection of
a large slowdown. It gives no guarantee for a small timing change.

The five quick comparisons took 223–230 seconds each including fault
injection and grading. All 40 same-build pairs matched on the discrete
record, including prompt hashes and token counts. The gate detected
the tool fault 5/5 times. Only one task reached the third execution.
It recovered on every repeat. The failed count rose from 4/11 to
5/11 while all four tasks still resolved. All 20 local pairs matched
in 470 seconds. Each side resolved 17/20 and finished 18/20. Wall
times are measured separately from exact equality.

The first quick experiment exposed stale bytecode after a same-size
edit. A host suspend and a refused model load interrupted later
attempts. The complete agent comparisons kept the 131,072 context
and used a 65,536-token GPU ring with host backing. The first Gym
comparison matched 6/19 traces. The [first recheck](h15-gym-recheck.json)
matched 12/19. Both resolved the same ten tasks within each pair
of arms. Synthetic Git IDs, pytest output and a Python object address
affected the prompts. The raw transcripts are preserved.

**Passed.** The [final Gym run](h15-gym.json) took 1,614 seconds with
19/19 exact pairs and 38 valid grades. Both arms resolved the same
ten tasks and finished ten. Seven did both. There were 95 failures
in 490 tool calls and 474 requests per side. One request per arm on
each long tier ended at a length cut without reply usage. Token counts
cover the recorded replies. The tool environment fixes synthetic Git
dates and removes volatile test progress from the model's copy. The
Rust CLI and release defaults are unchanged. Only public tasks and
the four eligible training repositories were used.

Host checks passed 273 workspace tests with 127 ignored, 34 default
and 37 native/Blink agent and CLI tests and 92 Python harness tests.
The four JSON reports matched byte for byte with Python hash seeds
13 and 47. All 35 GPU guard diagnostics were clean.

## H16 read-based editing

15 December 2026 · [Commands and evidence](h16.md) · [First run](h16-first.json) · [Follow-up](h16.json)

**Failed.** The first candidate missed the edit target with 5/16
failures on quick and 28/72 on local. It resolved 18/20 local tasks.
After clarifying the read requirement the quick comparison had 0/10
failed edits against 3/15. All four tasks finished and resolved on both
tool modes with both clients. Pipe results matched exactly.

Local failed edits fell from 11/46 to 5/47 (10.6%). The ceiling was
10%. The candidate resolved 16/20 against 17/20 on the paired baseline
and a historical pipe target of 19/20. Both arms finished 18/20.
Two tasks improved and three regressed. Neither length-cut submission
on the candidate side resolved. No stale writes were observed in
either candidate. The option remains disabled by default.

## H17 host baseline

15 December 2026 · [Replay script](../../tools/harness/h17.py) · [Measured outcomes](h17-before.json)

The saved H16 follow-up client ran with its normal editing interface
and stable tool results. The loopback fixture sent an invalid argument
after a valid edit in the same response, repeated a failed read, exhausted
the tool rounds, exhausted generated tokens and stalled a response past
the deadline. In five independent sessions the client sent zero closing
requests and saved zero completed turn revisions. No edit landed in the
isolated tree or original project. All five sessions resumed on turn two.
The deadline client disconnected while the fixture was waiting, producing
an expected broken pipe. The fixture supplies a false test claim on a
tool-free request. This baseline never reached that request.

```bash
mkdir -p target/h17 target/tmp
cp -n target/h16/guided/after-cli target/h17/before-cli
cp -n target/h16/server target/h17/server
export TMPDIR="$PWD/target/tmp"
for seed in 13 47; do
    PYTHONHASHSEED=$seed python3 tools/harness/h17.py target/h17/before-cli \
        >"target/h17/before-$seed.json" || test "$?" = 1
    cmp "target/h17/before-$seed.json" docs/harness/h17-before.json
done
```

Both baseline reports matched byte for byte. The archived client exits
with code 1 on this replay.

## H17 turn closing

15 December 2026 · [Commands and run notes](h17.md) · [Host outcomes](h17-after.json) ·
[Archived baseline comparison](h17-first.json) · [Same-build comparison](h17.json)

With `--close-turns` all five scripted interruptions produced a stable
answer and resumed without partial writes. The client withheld all five
fabricated test claims. The first XTX comparison exposed a change to
Git evidence in local prompts. Repeating all tiers with the same executable
on both sides isolated the new option. After a guard detected another job
between tiers, the runner verified all 16 quick trials before continuing.

Both quick modes finished and resolved 4/4 in both arms. Local answers
rose from 15/20 to 20/20 and resolved files from 14 to 16. Gym answers
rose from 10/19 to 19/19 with the same ten resolved patches by task.
All five previously resolved but unfinished runs now had answers.
The [audit](../../tools/harness/h17_report.py) found no unsupported
verification claims in the four local and eleven Gym closing reports.
H17 met its completion criteria. The paired gate failed on Gym with
102/507 failed calls against 95/490. Keep the option disabled by default.

## H18 repository tools

15 December 2026 · [Commands and run notes](h18.md) · [Paired results](h18.json)

On the 20,000-file, 64 MiB snapshot, a miss and a last-file hit took
159.16 and 158.99 ms at baseline. The new medians were 37.36 and 37.11 ms,
then 50.04 and 48.31 ms on repeat. All 2,000 short lines fit in one
read. The editing schemas without attachments cost 660 tokens against 696.

The XTX quick cohort resolved all four tasks per arm and mode. Full local
resolved 14/20 per arm, with two wins and two losses. Total requests rose
from 164 to 178, median full prompts from 2,016 to 2,307 tokens and
failed calls from 41/143 to 59/166. The local sample starts with a single
empty file and used search only four times across both arms. The separate
pipe matched exactly on 4/4 quick and 19/19 Gym pairs. Gym resolved
10/19 per arm. Keep `--repo-tools` off by default.

## H19 turn timing

15 December 2026 · [Breakdown and commands](h19.md) · [Measurements](h19.json)

**Failed the 10% time target.** The 4K warm verification turns spent
25.18%, 28.95% and 43.68% outside prefill and decode at 100, 5,000 and
20,000 files. Even at 100 files, tool execution alone averaged 16.93 ms
per round against a total non-model allowance of 12.02 ms. With 20,000
files the median two-round turn fell from 961.45 to 293.89 ms. At 100
files it rose from 233.51 to 238.29 ms. Each cell has five warm turns.

The two sweeps matched on prompts, messages, usage and check outcomes
for all 100 requests per arm, including setup. All 90 warm checks passed.
The maximum difference between summed round times and the independent
turn clock was 0.44327%. Across all nine cells, new immutable objects and
appended event and timing JSON stayed below 1.924 times new content
after the change. Session version 4 shares state across revisions. The
writer verifies its private check copy before reuse. Admission reuses
token IDs only through an identical special-token boundary.

The H15 exact comparison passed 47/47 pairs with valid grades on all
94 trials. Both builds resolved 4/4 quick tasks in each mode, 14/20
local and 10/19 Gym. H19 recorded all 681 requests. On the 161 local
and 473 Gym rounds with server timings, decode accounted for 66.68%
and 34.51% of round time respectively. Gym spent 50.68% in external
tools. The remaining four requests without a split are included in
the totals. Paired wall times give no evidence of a general speedup.

## Reproduction and restart commands

These are the invocations from the checkout root, abbreviated with shell
variables for the same paths. Preserve existing destinations. The raw runs
used distinct directories. For reruns choose new names for outputs, while keeping the
frozen inputs intact. No GPU commands here grant permission for a future session.

### H00 to H04

```sh
r=target/harness-ref
git status --short --branch
git rev-parse HEAD
cargo metadata --no-deps --format-version 1
rg -n 'engine_worker|tool_calls|finish_reason|thinking_budget_tokens|reasoning_effort|apply_template' crates
rg -n 'checkpoint|park_current|retained|kv_hot|seq_ctx|host_cache_budget' crates tools
cargo build --locked --release -p server -p cli
target/release/amd-engine info
target/release/amd-engine tokenize abc
target/release/amd-engine-server --print-config
target/release/amd-engine agent doctor
cargo test --release --locked -p server --test http
python3 -m unittest discover -s tools/multiagent
bash bench/results/r9700-20261212/candidate.sh
```

The original server HTTP tests passed 31 and ignored one. The last command
above failed at the remote identity check. The following XTX commands used
explicit user authorization, an idle card and the guarded wrapper. It
checks active servers, port, available RAM and VRAM, pins clocks and
records kernel diagnostics. The reference and candidate servers are frozen
in the raw directory. The wrapper also uses target/decision-ref/bench-endpoint.

```sh
r=target/harness-ref
x=tools/decision/xtx.sh
py=target/decision-env/bin/python
bash "$x" "$r/amd-engine-server" "$r/xtx"
bash "$x" "$r/amd-engine-server" "$r/reference" python3 tools/harness/reference.py
bash "$x" "$r/amd-engine-server" "$r/dev-server" "$py" tools/harness/development.py "$r/h04" "$r/dev"
```

### H05 to H10

```sh
cargo build --locked --release -p cli --features native,blink
python3 tools/harness/test_cli.py -v
bash "$x" "$r/candidate" "$r/xtx-new"
python3 tools/compare-xtx.py "$r/xtx/cold.jsonl" "$r/xtx-new/cold.jsonl"
cmp "$r/xtx/probe.json" "$r/xtx-new/probe.json"
DECISION_CTX=262144 bash "$x" target/release/amd-engine-server "$r/long-server" python3 tools/harness/window.py http "$r/http-long"
bash "$x" native "$r/long-local" python3 tools/harness/window.py native "$r/native-long"
bash "$x" native "$r/vision3" python3 tools/harness/media.py "$r/vision3"
for mode in run swarm swarm2; do
    bash "$x" native "$r/roles-$mode" python3 tools/harness/roles.py "$mode" "$r/roles-$mode"
    sleep 6
done
```

The long run used the 262,144-token engine class only on this measured
host. Use the actual per-slot limit before trying another device. The
first demo hit a Bubblewrap error because disabling nested user namespaces
also required explicit user namespace creation. The corrected sandbox was
retested without a host fallback. An earlier loop also repeated checks on
unchanged follow-ups. Verification now compares the turn's starting tree.
First demos and failure logs remain under the raw root.

### Run the public coding checks

Use a fresh directory, a trusted Docker setup with the pinned Moto image
already available and the local XTX safeguards. The script checks SHA-256
digests before parsing either dataset. The measured run used the frozen
HTTP server at `target/harness-ref/candidate` and the CLI built with
`native,blink` in HTTP mode. The XTX wrapper also records the benchmark
client at `target/decision-ref/bench-endpoint`.

```sh
set -eu
d=target/quality-repeat
mkdir "$d"
curl -fsSL https://raw.githubusercontent.com/openai/human-eval/master/data/HumanEval.jsonl.gz -o "$d/humaneval.gz"
curl -fsSL https://raw.githubusercontent.com/google-research/google-research/master/mbpp/sanitized-mbpp.json -o "$d/mbpp.json"
server=target/harness-ref/candidate
set -- python3 tools/harness/quality.py "$d" "$d/jobs-run" target/release/amd-engine "$server"
"$@" --freeze
bash tools/decision/xtx.sh "$server" "$d/server" "$@"
python3 tools/harness/quality_report.py "$d" "$d/jobs-run" "$d/server"
```

For a technical interruption, inspect the server and kernel logs first.
After resolving the cause, use a fresh wrapper log directory and append
`--resume` to the wrapped Python command. Keep the same frozen inputs.
The runner checks both file hashes before skipping a saved submission.
An incomplete checkpoint or a graded run blocks resumption. Never retry
a model failure for a better solution.

### Additional training seed

The [replication protocol](../../configs/decision/protocol.md#additional-training-seed)
uses the original pilot and frozen server. The commands below
define the extra plan and run it on the local XTX. Use fresh destinations
for a new collection. For a restart, keep the same plan and use a fresh
wrapper log directory. If the grades already exist, skip collection and
pass their directory as the second argument to the training script.

```sh
extra=runs/decision/harness-seed47
./tools/decision/run replicate --plan runs/decision/pilot --seed 47 --out "$extra"
bash tools/decision/xtx.sh target/decision-ref/server runs/decision/xtx/harness-seed47 \
    ./tools/decision/run collect --plan "$extra" --resume
./tools/decision/run audit --plan "$extra"
bash tools/harness/train.sh harness-expanded "$extra"
```

The merge requires a complete batch. It checks the original plan hash,
task order, image pins, controls, model and server build. It copies the
pilot into a fresh directory, preserves the original job IDs and appends
only the training blocks. Raw prompts, patches, grades and weights stay
in the private run directories.

### H11 and H12

Use [the H11 commands](h11.md#reproduction) for the controller and
[the H12 commands](h12.md#reproduction) for the public task matrix,
isolated edit demo and operator package. The following commands
document the earlier records.

The decision environment, offline assets, checksummed grader, local images
and original development records predated the harness. See
[the decision setup](../decision/README.md) for reconstructing that environment.
The training script refuses an existing output directory. To repeat use
`bash tools/harness/train.sh harness-repeat1` with a fresh name.

```sh
bash tools/harness/train.sh
./tools/decision/run audit --plan runs/decision/harness
PYTHONPATH=tools/decision target/decision-env/bin/python -c 'import json,parity; print(parity.check(json.load(open("runs/decision/harness/plan.json"))["cfg"]))'
bash "$x" native "$r/shadow" python3 tools/harness/shadow.py "$r/shadow"
bash "$x" "$r/candidate" "$r/dev-c-server" "$py" tools/harness/development.py "$r/cli-new" "$r/dev-c"
bash "$x" native "$r/dev-d-server" "$py" tools/harness/development.py "$r/cli-new" "$r/dev-d" --native
cargo build --locked --release -p cli --features native,blink
for arm in fixed shadow; do
    bash "$x" native "$r/pair-$arm" "$py" tools/harness/development.py "$r/cli-pair" "$r/dev-$arm" --native "$arm"
    sleep 6
done
bash tools/decision/operator.sh "$r/operator4"
(
    cd "$r/operator4"
    sha256sum -c adapter.sha256
    PYTHONPATH=. ../../harbor-env/bin/python -c 'from adapters.harbor_agent import DecisionAgent; print(DecisionAgent.import_path())'
    ../../harbor-env/bin/harbor run --help
)
PYTHONPATH=tools/decision target/decision-env/bin/python -m unittest discover -s tools/decision/tests
```

The native development child's argument order was corrected before the
successful run. An operator package contains only adapters, schemas, lock
and checksums. The trusted site must additionally supply the reviewed
binary and isolation. The Rust client receives one statement, starts in
an empty directory with a temporary state path and dispatches task tools
over pipes. The host runner owns enforcement of tool timeouts and the
private evaluator. The diagnostic model is excluded from that package. The optional native
shadow pair is a development-only path.

### Confirmation and final demo

```sh
cargo build --locked --release -p server -p cli
bash "$x" target/release/amd-engine-server "$r/xtx-final"
bash "$x" "$r/amd-engine-server" "$r/xtx-repeat"
python3 tools/compare-xtx.py "$r/xtx-repeat/cold.jsonl" "$r/xtx-final/cold.jsonl"
bash "$x" target/release/amd-engine-server "$r/xtx-confirm"
python3 tools/compare-xtx.py "$r/xtx-repeat/cold.jsonl" "$r/xtx-confirm/cold.jsonl"
cargo build --locked --release -p cli --features native
target/release/amd-engine agent doctor
bash "$x" target/release/amd-engine-server "$r/demo-server4" python3 tools/harness/demo.py http "$r/http-demo4"
bash "$x" native "$r/demo-local4" python3 tools/harness/demo.py native "$r/native-demo4"
for mode in swarm swarm2; do
    bash "$x" native "$r/budget-$mode" python3 tools/harness/roles.py "$mode" "$r/budget-$mode"
    sleep 6
done
./check.sh --offline --locked
./check.sh --quick --offline --locked
cargo test --locked --release -p cli -p agent --features cli/native,cli/blink
cargo clippy --locked -p cli -p agent --all-features --all-targets --no-deps -- -D warnings
target/decision-env/bin/ruff check tools/harness tools/decision/adapters/{rust_agent,live,harbor_agent}.py crates/agent/src/document.py
git diff --check
python3 tools/harness/report.py >docs/harness/measurements.json
```

The report exporter expects the retained raw runs and actual training
directory. It is an offline extractor for this series. It does not collect
new outputs or access private tasks.

## Verification and constrained hardware

The initial full CPU suite passed 244 with 126 ignored. The subsequent
full workspace run passed 247 with 126 ignored, including CPU logits,
tokenizer, image and video parity. The final round accounting and a
dirty-worktree test were checked separately with the optional features.
That suite passed 14 including eight CLI agent cases. The final quick
workspace pass after those changes passed 237 with 126 ignored. Nine Linux process
tests, 16 decision tests and 18 existing multiagent tests passed. These
counts overlap in scope and should not be added together. The operator
archive passed its SHA-256 check, Harbor import and help invocation.

```sh
python3 -W error::ResourceWarning tools/harness/test_cli.py -v
python3 tools/harness/constrained.py
target/release/amd-engine-server --ctx 16384 --kv q8 --seqs 1 --park-budget 1 --host-cache-budget 1 --host-expert-layers 22 --print-config
```

A replay with the native and Blink capable binary, both features idle, ran
on one CPU core under a 128 MiB address-space cap. It read two ranges and
reopened status, with a peak child RSS of 15,664 KiB. The server accepted
the reduced configuration in print-config mode. This is configuration and
client evidence only. A 16 GiB GPU, a small-RAM inference host, a slower
physical CPU and the R9700 remain untested here. Host-expert placement
uses additional system RAM. The caps above cover caches only.


All 32 GPU wrapper diagnostic files were empty and the clock mode
returned to auto. The final tested CLI build has the native and Blink
features compiled, both inactive by default. The ordinary CLI and server
build is documented in [the guide](README.md).
