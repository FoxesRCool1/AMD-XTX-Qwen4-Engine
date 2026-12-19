# Four private choices on the local XTX

This is an experimental measurement harness. Both the Cargo feature and the runtime switch are off by default. Scores never select a tool, edit a reply or authorize an effect. The historical H16–H18 dashboard and the checked-reply experiment are separate.

## Scope of the run

The reference is public commit `782647df069ece8c2cde1df5dd0733a3cab09b94`. The two shard hashes and template hash are in the plan. The engine is Qwen4-35B-A3B UD-IQ4_XS, one Q8 sequence, 262,144 context slots, a 106,496 position hot ring, F16 prefill in chunks of up to 2,048 and MTP2 on Main. The continuation uses greedy decoding with the normal MTP shortlist, without suffix drafting.

The fixed run uses a private synchronous example linked to the engine. A separate offline CLI replay dispatches a real Python check in Bubblewrap. The harness detects the stopped child, schedules its release independently and observes the unique tool receipt. The check and the probe use separate processes. The native adapter and diagnostics have separate tests. The measured times apply only to the private worker.

## Reproduction

Follow CLAUDE.md and bench/PROTOCOL.md. Use a vacant local RX 7900 XTX with no model server and the existing guard. Keep the 256 MiB device reserve. Supply `CRIMSON_MODEL` as the absolute path to the first local GGUF shard and `CRIMSON_BASE` and `CRIMSON_CANDIDATE` as absolute, fresh build directories. Run from the workspace root.

Build the baseline on the starting revision. Copy only `crates/engine/examples/probe4.rs` and its sibling `probe4/group.rs` into that tree as measurement equipment. Leave the engine and product sources unchanged and omit the probe feature. Use the same offline Cargo toolchain, profile and CLI flags in both trees.

```bash
cargo build --release --offline --locked -p cli -p server \
  --features cli/h20-demo,cli/native,cli/blink
cargo build --release --offline --locked -p engine --example probe4
mkdir "$CRIMSON_BASE"
cp target/release/{crimson,crimson-server,examples/probe4} "$CRIMSON_BASE/"
```

Build the candidate on the revision under test. The build directories contain a CLI, server and example each. The server executable is hashed but stays unloaded during example runs.

```bash
cargo build --release --offline --locked -p cli -p server \
  --features cli/h20-demo,cli/native,cli/blink,engine/probe4
cargo build --release --offline --locked -p engine --features probe4 --example probe4
mkdir "$CRIMSON_CANDIDATE"
cp target/release/{crimson,crimson-server,examples/probe4} "$CRIMSON_CANDIDATE/"
python3 -B tools/harness/test_probe4.py
OUT="$(mktemp -d)"
python3 -B tools/harness/probe4.py plan --profile xtx-128k \
  --depth 131072 --ctx 262144 --variants 4 --suffix 128 --max-replay 64 \
  --warmup 5 --runs 100 --blocks 2 --seed 11 --out "$OUT/plan.json"
python3 -B tools/harness/probe4.py run --plan "$OUT/plan.json" \
  --baseline "$CRIMSON_BASE" --candidate "$CRIMSON_CANDIDATE" \
  --model "$CRIMSON_MODEL" --out "$OUT/results.jsonl"
python3 -B tools/harness/probe4_report.py --plan "$OUT/plan.json" \
  --input "$OUT/results.jsonl" --out "$OUT/report" --strict
```

Keep the original JSONL on interruption. A new run needs a fresh path. Strict mode fails on incomplete runs, synthetic data, invalid text controls or a target miss. A valid score measurement can coexist with invalid text. A text cutoff is always invalid.

## What the receipt establishes

* The plan fixes 2,310 run IDs. Each block starts three fresh workers sequentially. Baseline and disabled workers provide idle and check controls. The enabled worker alternates arm order by repetition. The 12 generated Python cases rotate through all 24 execution orders. The external parser checks which call binds. An incorrect semantic answer remains an error even at zero numerical delta.
* R uses the real import. F switches the active import, P changes a distractor and S reverses the candidate order. Only R and S have a symmetric margin in the four-way test. The additional six-way experiment reverses F and P as well. A tie yields no choice.
* The shared lease saves Main, restores the common recurrent checkpoint, prefills through the first token difference, freezes the private state once, rewinds three times and synchronously restores Main. The raw path gathers two float32 outputs from the full model head before penalties and sampling. The reference uses four fresh leases with full host readback at matching cuts. Every trial checks the next eight greedy tokens, cache reuse and MTP round counts. The separate no-draft diagnostic compares full next-step logits.
* All controller timestamps ending in `_ns` use monotonic nanoseconds. Worker durations are independent intervals. The group clock includes variant construction, rendering, tokenization, dispatch, copies, score retrieval, release and validation. The follow-up runs outside that interval. Next Main means dispatch of that follow-up. It is not a first-token timestamp. Check setup and teardown count toward the controller turn. The overlapping arm must finish strictly before tool end. The after-check arm is a timing control.
* Memory fields are bytes unless labeled KiB. For each of allocator and driver, add the nonnegative warm increase over the baseline to the nonnegative transient increase above the local pre-group value. Take the larger result. The allocator tracks device and BAR buffers. The driver trace samples the whole card roughly every millisecond. Driver-internal command storage can escape sampling. Inspect the reported worst gap. Cumulative transfer volume differs from peak allocation. The initial recurrent checkpoint transfer is 66,213,888 host-to-device bytes. The remaining lease copies are device-local. Host RSS is separate.
* Only shared idle and during-check score arms have the joint acceptance limits. Each block needs five warm-ups plus 100 measured groups, each strictly below 300,000,000 ns and 209,715,200 bytes. Percentiles use nearest rank. Intervals resample complete generated cases, which do not establish performance on independent projects.

## Independent diagnostics in the extended tree

```bash
cargo build --release --offline --locked -p engine --features probe4 --example h20_logits
export HARNESS_CLI="$PWD/target/release/examples/h20_logits"
export PROBE4_MODEL="$CRIMSON_MODEL" PF_F16=1 PF_MAX_TOK=2048
python3 -B tools/harness/probe4_inputs.py 0 0 | \
  bash tools/decision/xtx.sh native "$OUT/cold" "$HARNESS_CLI" --probe4 4096 131072
python3 -B tools/harness/probe4_inputs.py --curve 0 | \
  bash tools/decision/xtx.sh native "$OUT/curve" "$HARNESS_CLI" --curve 131072
```

The curve is exploratory with drafting off. It reports actual lengths and rejected replay distances. Short inputs use a compact choice exercise. The natural Python exercises retain their complete evidence. No curve result substitutes for a required run.

The native experiment requires `cli/probe4`, `AMD_H20_SIDE=1`, `CRIMSON_PROBE4=shadow`, `--hash-weights` and a measured positive `CRIMSON_PROBE4_P95_NS`. Only the in-process adapter can hold a ticket. It requires both private capabilities and known weights. An admitted request binds the input, schema and workspace. Only a single eligible local run_check can consume that snapshot after dispatch. The observer uses a synthetic import question and discards scores. It never uses the public serial fallback. The scheduler requires ten prior samples for that snapshot, check type and prepared state. Both remaining time at the lower decile and remaining turn budget must exceed the supplied p95 plus 20 ms.

Run ignored GPU tests by first compiling with `cargo test --no-run` and passing the individual test executable through the same XTX guard, one at a time. Use `--ignored --test-threads=1 --nocapture` with the exact native test name. The agent test requires an unused `PROBE4_TEST_OUT` path. Its always-start mode exists only in the test. The server test covers ticket refusal, reuse and stale owners. These diagnostics do not authorize deployment. A blind comparison of completed tasks and independent evidence is still required.
