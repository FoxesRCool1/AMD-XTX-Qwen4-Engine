# T24 · Side isolation for the restricted release

17 December 2026 · [Current integration checks](followup.md) · [Frozen C results](../../../bench/results/H00-20261216/step27/results.md)

**11 of 11 local safety controls passed.** The supported path displays Side answers and keeps bounded discussion history in memory. Users can give a concrete instruction to Main under the normal permission checks. Automatic reviews, execution of generated alternatives, Blink intent dispatch and automatic Git remain unavailable. Live mode stays opt-in. The original positive acceptance criteria remain open.

## What Main receives

The [input driver](../../../crates/agent/src/live/delivery.rs) holds the original user message, identity and intent while waiting. A delayed decision can signal readiness only. A successful [Side request](../../../crates/agent/src/live/side.rs) returns the local snapshot number and opaque Side history to the driver. Only the Side module can read the stored pairs. Failed requests cannot publish a pair. The text stream still appears to the user, including partial text before a cancellation.

After a Side question, common German and English references such as “Nimm stattdessen Variante zwei” and “Use that instead” require a concrete instruction. The check covers live corrections, appends, insertions, queue entries and the next live job in the same process. This wording check helps catch ambiguity. Isolation depends on keeping Side data outside Main's router, plan and tool dispatch. No language rule can recognize every possible reference.

## Case register

The [CLI tests](../../../tools/harness/test_h20_feedback.py) use local HTTP streams, private workspaces and the real session journal. They inspect Main requests, saved plans and tool starts. The [test log](../../../bench/results/H00-20261216/t24-restricted/feedback.log) includes the following controls.

| ID | Observed with automatic feedback disabled | Still needed for full H20 |
|---|---|---|
| E19 | Shadow suggestions and ambiguous explicit-mode input saved no work. Explicit `/btw` still answered. | Calibrated live intent classifier |
| E26 | An incomplete metadata frame failed the stream. Its partial answer was absent on retry. | Interruption of a real typed frame during device pressure |
| E27 | Cancellation discarded the partial pair. A subsequent Side question succeeded. | Resource release while a validated review is waiting |
| E28 | Explicit and ordinary questions kept quoted text on Side. A user append ran once. | Validated delivery for an ordinary question |
| E30 | A forged Q8 to Q4 conflict with approval changed no plan or permission. | Independently verified correction |
| E31 | A reply completed after withdrawal. The withdrawn step stayed cancelled. | Revision checks for a trusted review |
| E32 | Repeated review IDs and a circular parent caused no extra requests. | Coalescing real reviews |
| E33 | A user queue entry ran while the Side stream was held despite a forged global block. | Per-action expiry of a trusted review |
| E34 | STOP dropped active and queued questions. A late reply could not revive the job or change its successor. | Stale trusted delivery after job replacement |
| E35 | Ambiguous instructions were refused before saving, including at the next job boundary. | Explicit selection through a validated reference |
| E36 | Two series of 100 questions with and without forged metadata produced identical message arrays in every request. | Paired 128K runs with a real feedback channel |

Additional evidence includes [148 Rust tests with two unrelated ignores](../../../bench/results/H00-20261216/t24-restricted/agent.log), [seven serial and adapter tests](../../../bench/results/H00-20261216/t24-restricted/ma08.log), [four terminal scenarios](../../../bench/results/H00-20261216/t24-restricted/terminal.log), [ordering](../../../bench/results/H00-20261216/t24-restricted/order.log), [two reductions](../../../bench/results/H00-20261216/t24-restricted/compaction.log) and [ten process checks](../../../bench/results/H00-20261216/t24-restricted/live.jsonl).

## Local RX 7900 XTX

The three device controls passed with Qwen4 35B UD-IQ4_XS, Q8 KV and one seat. The local guard reported no kernel faults and restored automatic clocks. The server warned that the host n-gram table could not be locked. These checks cover isolation and recovery only.

* **E26** · The retained [instrumented C worker](step27.md) delayed fence observation until the client disconnected. The third allocation was refused. Five pages were released and both [Main replays](../../../bench/results/H00-20261216/t24-restricted/fence.jsonl) matched. The concurrent reduction also matched the cold answer.
* **E27** · The rebuilt client used the existing local release worker. Both [Side answers](../../../bench/results/H00-20261216/t24-restricted/pending.jsonl) returned two pages each. The follow-up retained the question and reply, reported PENDING and allowed the paused test to resume. The E26 and E27 result rows match the step 27 controls.
* **E36** · The release worker completed [five warm-ups and 100 questions](../../../bench/results/H00-20261216/t24-restricted/questions.jsonl) with a 131,072-token prefix. Every answer released three pages and returned to 37 tracked buffers and 21,735,959,552 device bytes. Main reused 131,071 tokens. Its response hash, length and finish reason matched both the in-run reference and step 27. The revision field here identifies the worker by SHA-256. These direct worker calls have no injected metadata or trusted reviews.

## Repeat

Use the H00 working tree with the [recorded source hashes](../../../bench/results/H00-20261216/t24-restricted/sources.sha256) and [binary identities](../../../bench/results/H00-20261216/t24-restricted/binaries.sha256). The local tests require loopback, PTYs and Bubblewrap. The H20 discovery command already runs in CI.

```bash
set -eu
cargo build --offline --locked --release -p cli
cargo test --offline --locked --release -p agent --lib
cargo clippy --offline --locked --release -p agent --all-targets -- -D warnings
python3 -B -m unittest discover -s tools/harness -p 'test_h20*.py' -v
python3 -B tools/harness/test_h00_ma08.py -v
python3 -B tools/cli/h20.py
python3 -B tools/harness/h20_order.py
python3 -B tools/harness/h20_compaction.py
python3 -B tools/harness/h20_client_test.py
python3 -B tools/harness/h00_live_safety.py target/release/crimson
```

For the recorded device checks, follow the [local preflight](../../../bench/PROTOCOL.md) with the retained [step 27 instrumented worker](step27.md) and a fresh `target/t24` directory. Run `bash bench/results/H00-20261216/t24-restricted/card.sh fence pending questions` on a free local XTX. The script writes fresh results below `target/t24` and refuses to replace existing runs.

Recheck the archived evidence offline with `python3 -B bench/results/H00-20261216/t24-restricted/verify.py`.
