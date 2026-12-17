# Step 15 · Session storage and H19 follow-up

16 December 2026 · [Work list](../../../todo/2026-12-16-h00.md) · [RC1](acceptance-b.md) · [Measurements](../../../bench/results/H00-20261216/step15/)

**F32 passes. F31 and the 4K H19 time budget remain open.** This is the
working tree on `3a76532`. The saved `h00-b-rc1` tag still refers to
`8a77ee4`. No release, general acceptance of B or start of step 17.

## Session growth

The fixture runs a real CLI over loopback on ext4 with synthetic text.
Each timing is the median of 20 complete turns ending at 100 or 1,000.
The second case includes writing, attaching and detaching a different
note each time. The two candidate runs bracket a fresh run of RC1.
Space is measured after close and before collection in decimal MB.
The independent file count uses unique inodes and `st_blocks × 512`.

| Workload | Client | ms at 100 | ms at 1,000 | F31 | Allocated MB | Logical MB | F32 |
|---|---|---:|---:|---:|---:|---:|---:|
| Text | [RC1](../../../bench/results/H00-20261216/step15/b-growth.jsonl) | 9.507 | 25.555 | 2.6880× | 35.20 | 6.30 | 5.5847× |
| Text | [Candidate](../../../bench/results/H00-20261216/step15/store.jsonl) | 2.941 | 5.504 | 1.8715× | 8.28 | 8.27 | 1.0015× |
| Text | [Repeat](../../../bench/results/H00-20261216/step15/repeat-growth.jsonl) | 2.888 | 5.627 | 1.9484× | 8.28 | 8.27 | 1.0015× |
| Attachments | RC1 | 14.123 | 40.793 | 2.8884× | 48.83 | 12.96 | 3.7691× |
| Attachments | Candidate | 4.606 | 7.830 | 1.7000× | 17.05 | 15.55 | 1.0963× |
| Attachments | Repeat | 4.500 | 6.793 | 1.5096× | 17.08 | 15.58 | 1.0961× |

The T11 result covers counting, bounded growth, memory, WAL and collection.
The JSON records the two performance decisions separately. The F31 ceiling
is 1.5× for the complete turn. The F32 ceiling is 3× allocated over logical
bytes. The first candidate run also passes that limit against RC1's smaller
logical sizes. Existing sessions with legacy files or backup copies can
still take more space.

### F31

One writer remembers the serialized message prefix and its last verified
link after commit. Reuse requires an exact ordered byte match and the same
SQLite `data_version`. Rollback cannot publish a link. Collection invalidates
the cursor. An external SQLite commit forces revalidation. Full reads and
collection still check hashes. Raw storage damage outside SQLite can remain
unnoticed until a read. Regression tests cover order changes, rollback and
damage from a second connection.

RC1 storage time grew from 7.370 to 19.736 ms on text turns.
On the first candidate run, median storage time went from 1.064 to 1.385 ms
for text and 1.147 to 1.428 ms with attachments. The larger increases for text
were template and tokenization (0.857 to 2.214 ms) and transport (0.398 to
0.896 ms). Component medians need not sum to elapsed time. The client now
avoids an extra request copy and decodes token IDs directly.

In a [separate probe](../../../bench/results/H00-20261216/step15/fixture.json),
the sum of the three HTTP handler CPU times grew from 0.370 to 1.982 ms
per text turn (window medians). The probe spans reading each POST through
building its reply, excluding the send. It ran alongside other tests. This
fixture has no audited tokenizer boundary. Both template and chat receive
the full messages and tokenization receives the rendered prompt. The
next experiment is to profile request serialization and token admission
separately on the same fixtures, with exact prompt and token comparisons.
Keep the full turn as the gate.

### F32 and compatibility

History format 6 packs state roots, linked messages, tests and large fields
under their SHA-256 keys in the event transaction. Old objects stay readable
in place. Workspace maps and files, archives, attachments and evidence keep
their independent lifetimes. An empty workspace gets a marker so that a
missing database cannot look like a new session. Read-only inspection
preserves the version. The first write saves a verified copy before upgrade.
See the [rollback instructions](../README.md#going-back-to-an-older-client).
Only disposable sessions were upgraded.

Collection traces the live history and each backup against its own database.
It retires revisions and deletes unreachable packed rows in one transaction
before checking ownership and leases again for loose files. `reusable_bytes`
counts packed payload bytes available for reuse inside SQLite. They are
included in `unused_bytes`. The database need not shrink. The harness
verifies every packed hash, runs SQLite `quick_check` before and after GC
and compares the measured byte difference to the reported amount.

[All 47 storage checks](../../../bench/results/H00-20261216/step15/store.jsonl)
passed across separate invocations of the final default build. This includes
reading, upgrading and going back with v2, v3, v4, v4-pins and v5 clients.
The harness exercised process kills and injected ENOSPC and EIO during
v2, v4-pins and v5 upgrades, full disk, WAL recovery, damaged histories,
foreign objects and copies. Physical power loss remains in step 27.
Step 21 inherits both packed and loose representations.

## H19

[Complete run](../../../bench/results/H00-20261216/step15/h19.json) on the
local RX 7900 XTX. The A client (`e57b2b8`) and native/Blink candidate used
the same RC1 worker over HTTP. Q8, 131,072 context, 65,536 hot tokens, one
slot, 1,024 prefill chunk, depth 2. Each sweep starts a fresh guarded worker.
Order alternates by cell. Each pair excludes setup and measures five warm
turns per arm. Times are median / nearest-rank p95 in ms. With five samples
p95 is the maximum. Error is the largest clock discrepancy across both arms.
The write column compares candidate logical bytes written with added bytes.

| Input | Files | A ms | Candidate ms | A outside % | Candidate outside % | Error % | Write ratio |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 4K | 100 | 241.0 / 368.1 | 218.5 / 230.0 | 32.73 | 19.98 | 0.33 | 1.9797 |
| 4K | 5,000 | 293.2 / 315.0 | 239.2 / 262.0 | 41.28 | 26.82 | 0.47 | 1.9784 |
| 4K | 20,000 | 503.1 / 585.8 | 280.3 / 349.2 | 65.50 | 39.53 | 0.61 | 1.9765 |
| 32K | 100 | 245.9 / 258.9 | 229.0 / 241.1 | 27.94 | 21.46 | 0.38 | 1.9820 |
| 32K | 5,000 | 320.9 / 332.2 | 240.0 / 259.6 | 42.00 | 26.61 | 0.76 | 1.9782 |
| 32K | 20,000 | 484.5 / 613.2 | 282.5 / 343.1 | 65.67 | 39.16 | 1.30 | 1.9801 |
| 128K | 100 | 293.0 / 322.4 | 260.7 / 276.5 | 32.55 | 24.18 | 0.71 | 1.9859 |
| 128K | 5,000 | 348.9 / 377.1 | 277.8 / 303.2 | 43.16 | 29.13 | 0.44 | 1.9938 |
| 128K | 20,000 | 536.5 / 597.2 | 317.2 / 395.5 | 63.77 | 40.01 | 0.48 | 1.9822 |

All 90 warm turns matched on prompts, messages, usage and check digests.
Each ran one successful check. All nine pairs passed the 2% clock limit
and all nine candidate write ratios stayed below 2×. The driver now counts
packed bytes outside the timed interval. The independent report verifies
the hashes and reconciles total growth. For archived RC1 runs use the driver
and report from `3a76532` to match the recorded driver hash.

The full run overlapped host tests and a build. It preceded the empty-project
marker, which none of these nonempty trees use. The worker reported that
the n-gram table could not be locked into RAM. These are local observations
on one workload. The strict report returned 1 for the three 4K overhead misses.

The [reverse-order 4K run](../../../bench/results/H00-20261216/step15/reverse.json)
used the final native/Blink client after the host suites finished. All
30 warm turns passed the same comparisons. The maximum clock discrepancy
was 0.54%. The strict report again failed only on outside time. At 100,
5,000 and 20,000 files the candidate measured 20.05%, 32.87% and 39.63%
outside the model. Median / p95 times were 221.4 / 231.6, 271.5 / 300.2
and 281.8 / 355.7 ms. The 5,000-file result varied most across runs.
All four guard diagnostics were empty and power mode returned to auto.

### What still costs time

The [scan probe](../../../bench/results/H00-20261216/step15/scan.rs) used
the same read and hash function in both modes. Ten alternating pairs on
warm H19 trees produced identical maps and omissions. Median serial and
parallel times were 0.57 and 0.58 ms for 100 files, 29.77 and 6.44 ms for
5,000, and 121.17 and 23.35 ms for 20,000
([samples](../../../bench/results/H00-20261216/step15/scan.json)).
The small tree stays serial. Read-only inspection fans out to at most eight
workers. Capture remains serial. The scanner still reads file contents,
checks the Git allowlist when present and enforces global size limits.
Tests cover equal-size edits with identical mtime, symlinks, omissions and
new paths. Tree clones share immutable serialized bytes and a digest.
Mutable access invalidates both. Persistence compares full object bytes.

At 4K and 100 files the model took 176.25 ms per turn on average. A 10%
outside share permits 19.58 ms for everything else. The isolated tool
alone took 32.39 ms per turn before staging. At 20,000 files staging and
verification of the private check tree added 33.00 ms per turn and the
`other` category, which includes live verification, took 32.97 ms. These
are two rounds per turn. Next isolate interpreter and sandbox startup from
discovery, then profile private-tree enumeration separately. Keep every
check fresh and preserve isolation and detection of external edits.

## Host checks

[Build hashes, test counts, replay and function measurements](../../../bench/results/H00-20261216/step15/checks.json)
cover the default and native/Blink release clients. The agent library passed
81 tests with the opt-in H18 search benchmark ignored. All 169 Python tests
passed with the Blink diagnostics. Retention replay restored 28 messages
after collection. Agent Clippy with warnings denied, Rust formatting, line
limits and Ruff passed. The full workspace acceptance suite is outside this
targeted retest.

## Repeat

Use the [original fixture builds](session-store.md) in `target/old` and add
`v5` from `8a77ee4`. Use a private ext4 temporary directory. Keep other
host suites idle while timing growth. The CLI test uses the local fixtures
and the Blink diagnostic inputs described in [the RC1 review](acceptance-b.md).

```sh
cargo build --offline --locked --release -p cli
export TMPDIR="$PWD/target/step15/home"
mkdir -p "$TMPDIR"
cli=target/release/crimson
python3 -B tools/harness/h00_store.py "$cli" --old target/old --only cleanup,damage,upgrade
python3 -B tools/harness/h00_store.py "$cli" --only growth --out "$TMPDIR/growth.jsonl"
PYTHONPATH=tools/harness python3 -B bench/results/H00-20261216/step15/fixture.py "$cli"
cargo test --offline --locked --release -p agent --lib
cargo clippy --offline --locked --release -p agent --all-targets -- -D warnings
```

For fresh H19 runs use the [local preflight and guard](regressions.md#repeat)
and a new private directory with `timed-cli`, `after-cli` and `server`.
Set `py` to the offline decision interpreter. Run each comparison separately.
The original reverse script creates its own `reverse` directory.

```sh
r=target/step15/new
export PYTHONPATH=tools/harness
"$py" -B tools/harness/h19.py "$r" "$r/live" timed after
python3 -B tools/harness/h19_report.py "$r" "$r/live"
cp bench/results/H00-20261216/step11/reverse.py "$r/"
"$py" -B "$r/reverse.py"
```

To repeat the scan probe in a disposable test checkout, append the linked
`scan.rs` snippet to `crates/agent/src/workspace/scan.rs` and run
`SCAN_ROOT="$PWD/$r/live" cargo test --offline --locked --release -p agent --lib h19_scan_cost -- --nocapture`.
The probe is absent from both measured clients.
