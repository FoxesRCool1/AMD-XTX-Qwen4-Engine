# Step 16 follow-up · Turn costs and Side isolation

[Work list](../../../todo/2026-12-16-h00.md) · [RC2 checkpoint](step16.md) · [Measurements](../../../bench/results/H00-20261216/step16-followup/results.md) · [Builds](../../../bench/results/H00-20261216/step16-followup/builds.json)

**Restricted.** Keep `h00-b-rc2` at `ec6da88` as the local fallback.
This follow-up does not enable automatic feedback, a model switch or
the optional experiments. No adapter work has started.

## F31 · Cost of a long turn

In `6073b07` an ordered transcript owns a unique in-memory identity.
Only appending to the same sequence preserves that identity. Clear,
replacement, deserialization, a clone and mutable access all invalidate
reuse. A committed cursor holds a strong reference, the SQLite data
version, count and last verified link. It no longer retains the whole
encoded history or serializes it at every save. The 512-byte inline
threshold and format 6 representation are unchanged.

The storage regression exercises two branches with different suffixes,
a key-order edit in an older message, a rollback, clearing, reloading
and external damage. A second connection still invalidates the cursor.
As before, reading and collecting verify hashes. Damage outside SQLite
can remain undetected until a read.

[Growth](../../../bench/results/H00-20261216/step16-followup/growth.jsonl)
and [repeat](../../../bench/results/H00-20261216/step16-followup/repeat.jsonl)
ran after the host suites on ext4 with the original loopback fixture.
The median storage span at 1,000 was 1.046 and 1.043 ms on text turns,
down from 1.292 ms in the [control](../../../bench/results/H00-20261216/step16-followup/before.jsonl).
The full text turn took 5.052 and 4.900 ms, 1.8304× and 1.8015× the
median ending at 100. Attachments measured 1.4855× and 1.6753×.
One of four measurements met 1.5×. F32 passed all four. An unrelated
workload held the GPU during parts of these CPU runs.

[Separate probe](../../../bench/results/H00-20261216/step16-followup/turn-cost.json).
The digest of all prompts and token sequences across the 1,000 text turns
matched the previous build. This includes compaction previews and the
admitted digest in every chat request. The three POST handlers on the
synthetic server took 0.359 and 2.064 ms of thread CPU at the two windows.
This measures reading the request through building the response, excluding
sending and the independent assertions. The [Rust microbenchmark](../../../bench/results/H00-20261216/step16-followup/serialize.jsonl)
on captured inputs measured 0.024 and 0.134 ms for serializing all three
requests and 0.016 and 0.100 ms for parsing the token array. Each sample
is the mean of 50 repetitions, then the median across 20 inputs. The
raw requests stay outside Git. These observations do not replace the
complete-turn gate. The fixture has no verified tokenizer boundary.
Reusing arbitrary token prefixes or dropping old messages would break
admission. The next comparison needs an exact, bounded incremental
preview with a full-render control.

## H19 · Cost of verifying a project

In `70a0bd1` the private check directory and live project share a bounded
directory scheduler. Small staged trees enumerate serially. Large trees
can distribute directory enumeration over eight workers. Staging still
checks hidden entries, empty directories, links and every expected file
hash before binding the tree. Live verification still loads the saved
revision, reads and hashes the map object and checks the actual project.
It only skips decoding a map when its entire representation equals the
current immutable map. Neither timestamps nor a previous test outcome
can authorize reuse.

[Module graphs and function sizes](../../../bench/results/H00-20261216/step16-followup/focus.json)
show the same 30 top-level agent modules, 146 estimated edges and largest
component of 22. Workspace dependencies did not change. The new transcript
lives inside session. The scanner fell from 61 to 38 Clippy lines, with
26 lines for the shared scheduler. Private verification moved from 35
lines to a 14-line coordinator and a 29-line directory walk. The session
append function fell from 25 to 15. See the [complexity summary](../../../bench/results/H00-20261216/step16-followup/complexity.md).
Tests cover missing and unexpected entries across 16 directories, same-size
content changes and a damaged map despite an in-memory match.

[Host replay](../../../bench/results/H00-20261216/step16-followup/replay.jsonl)
used eight check turns per cell, excluding the first materialization
from the medians. At 20,000 files the medians were 106.26 and 87.21 ms.
At 5,000 they were 56.39 and 53.71 ms, at 100 they were 40.10 and 40.31 ms.
These pairs ran during pin tests. No general speedup is inferred.

[Sandbox startup](../../../bench/results/H00-20261216/step16-followup/start.jsonl)
used two warm-ups and ten measured runs per command in alternating order.
At 100 files, sandboxing a trivial executable took 2.99 ms, starting
Python 10.59 ms, importing the unittest modules 28.36 ms and running
discovery with one passing test 32.95 ms. Each figure includes startup.
At 20,000 files the check took 33.50 ms. With a 180 ms model turn the 10%
limit allows 20 ms outside inference, less than this isolated check alone.
Keep each check fresh and isolated. A different startup strategy needs
separate parity and isolation evidence before adoption.

[Full matrix](../../../bench/results/H00-20261216/step16-followup/h19.json).
The A client and the native/Blink candidate used the same RC1 server.
All 90 warm turns matched on prompts, messages, usage and check digests.
The worst clock discrepancy was 1.63% or less. All candidate write
ratios were below 2. At 4K the outside shares were 31.07%, 25.38%
and 51.39% for 100, 5,000 and 20,000 files.

The first sweep finished before another GPU job took the card. The
second sweep was refused before startup and [resumed](../../../bench/results/H00-20261216/step16-followup/resume.py)
when the card was free. The script checked the manifest and all nine
completed cells before starting the missing arms. After the last cell
and worker shutdown the outer check reported another active job. Both
kernel diagnostic logs were empty. The strict offline report checked
all hashes and the engine configuration and returned 1 for the three
4K misses. Treat this as a loaded run with a failed postflight. Host
regression tests overlapped this run, including CPU reference inference.

The [reverse run](../../../bench/results/H00-20261216/step16-followup/reverse.json)
also matched the 30 warm turns. It measured 19.91%, 24.87% and 36.40%
outside the model. In the 5,000-file candidate the first timed turn had
a gap of 7.58 ms between elapsed time and the sum of round clocks
(2.88% against 2%). The other four gaps were 0.72 to 0.86 ms. Retain
this failure separately. The storage fault sweep was running concurrently.

[Isolated repeat](../../../bench/results/H00-20261216/step16-followup/isolated.json).
Both sweeps ran after the host suites and growth tests, with the same
binaries, seed and guard. The worker shut down cleanly, both diagnostics
were empty and clock mode returned to auto. All 30 warm turns matched.
The largest clock gap was 0.60% and the write ratios were below 2.
At 100, 5,000 and 20,000 files the medians were 221.42, 233.91 and
268.90 ms on B against 236.89, 295.13 and 480.53 ms on A. The outside
shares were 20.38%, 25.41% and 37.16%. The 10% limit remains unmet
even without the concurrent tests. These are local results for this
specific check workload.

## T24 · Side answers and permissions

The [new event tests](../../../tools/harness/test_h20_feedback.py) in
`86b8b63` exercise an ordinary question and an explicit `/btw` while
Main is paused. Forged review metadata and a fake action in visible
text do not reach the Main prompt or start a tool. A cancelled partial
answer does not enter the next Side request. Ambiguous assent leaves
the stored plan unchanged. An explicit user append starts exactly once.
These cases run in the existing CI discovery of `test_h20*.py`.

The [case register](../../../bench/results/H00-20261216/step11-followup/t24.jsonl)
still has five open cases. E26 and E27 need interruption and release
with a genuine review pending. E28 needs a positive typed review for
ordinary questions. E35 needs validated references to alternatives.
E36 needs a paired feedback workload. The current backend provides no
trusted review channel. Generated JSON is never an approval. Keep the
six unsupported cases separate.

Before the client changes, the local RX 7900 XTX reran RC2 with seed 11.
All seven pin revisions and all 360 answers at 4K, 32K and 128K matched.
Neither the neutral-history control nor the optional guide was active.
The pin guard reported no kernel fault.

## Reproduction

Run in a private directory on ext4 with the existing offline inputs and
five historical clients. Follow the [RC2 commands](step16.md#repeat)
for the storage, work, live and golden drivers. Use `6073b07` for the
default and native/Blink release clients and `86b8b63` for the test tools.
The workspace passed 398 tests and native/Blink passed 234. The default
Python harness passed 172 of 174. The two skipped shadow checks
[passed separately](../../../bench/results/H00-20261216/step16-followup/shadow.json)
on the native/Blink client using the existing diagnostic bundle.
The [host list](../../../bench/results/H00-20261216/step16-followup/host.jsonl)
is an incremental rerun. The clean package evidence in step 16 belongs to
RC2. Do a fresh checkout and both packages before promoting a new fallback.

For the diagnostic, place a copy of the archived scripts in a new
private directory. Keep both clients and all raw data there. Run the
following from the main checkout. Use the same release flags and Cargo
features for both clients. The archived `before` is from `89891eb` and
the `h19` replay client was built with the sources committed in `70a0bd1`.
The storage, work and golden client contained both patches before the
second commit, with the first revision in its build string.

```bash
set -eu
umask 077
out=$(mktemp -d "$HOME/h00-followup.XXXXXXXX")
d=bench/results/H00-20261216/step16-followup
cp "$d"/{check.py,turn_cost.py,serialize.rs,serialize.sh,replay.py} "$out/"
export TMPDIR="$out" PYTHONPATH=tools/harness
for item in before:89891eb h19:70a0bd1 release:6073b07; do
    tag=${item%:*}
    git worktree add --detach "$out/$tag-src" "${item#*:}"
    cargo build --manifest-path "$out/$tag-src/Cargo.toml" --locked --offline \
        --release -p cli --bin crimson --message-format=json >"$out/build.jsonl"
    cp "$out/$tag-src/target/release/crimson" "$out/$tag"
done
for name in growth repeat; do
    python3 -B tools/harness/h00_store.py "$out/release" --only growth --out "$out/$name.jsonl"
done
python3 -B "$out/turn_cost.py" "$out/before" "$out/release" "$out/requests-final"
(cd "$out/release-src" && bash "$out/serialize.sh")
python3 -B "$out/check.py"
python3 -B "$out/replay.py" "$out"
HARNESS_CLI="$out/release" python3 -B tools/harness/test_h20_feedback.py
python3 -B "$d/review.py"
```

For GPU commands use the [local preflight](step11-followup.md#repeat)
and [H19 setup](step15.md#repeat). Use the A client, native/Blink client
from `6073b07` and the same RC1 worker as in step 15. Run the reverse
4K script first. The review exits 1 on a performance miss and 3 when
only incomplete T24 evidence remains. Neither exit is a release pass.
