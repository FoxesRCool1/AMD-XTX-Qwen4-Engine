# Full terminal queue · T19 and Q-T04

Step 09 of the [work list](../../../todo/2026-12-16-h00.md), 2026-12-16. **F01 is fixed in
`3a481df`.** While the first request waits, submit 32 more and type `/queue` or select Queue
with Ctrl+P. Both paths used to report “Queue full”. In the same state, an approved settings
change could take a 33rd place.

| Build | PTY with scripted replies | PTY with local RX 7900 XTX |
|---|---|---|
| A `e57b2b8` | [6 PASS, 13 FAIL](../../../bench/results/H00-20261216/queue-a.jsonl) | [FAIL opening the queue](../../../bench/results/H00-20261216/queue-card-a.jsonl) |
| `3a481df` | [19 PASS](../../../bench/results/H00-20261216/queue-09.jsonl) | [PASS, 33 answers in order](../../../bench/results/H00-20261216/queue-card-09.jsonl) |

## What changed

[Terminal admission](../../../crates/agent/src/ui/admission.rs) handles local controls before
checking space for work. All terminal inserts go through `Ui::enqueue`, including startup,
settings and review. A correction goes in first, then the active turn gets the stop request.
A refusal keeps the draft, cursor, undo stack and history. Private MCP arguments are hidden
in queue labels and excluded from input history. Selecting the entry for editing shows its text.

A confirmation that finds no space opens the queue. Closing it returns to the original preview
for a fresh decision. While either panel is open the next task waits. Ctrl+C still stops a
regular turn and leaves the queue in place. In opt-in live mode, global stop clears the queue,
including its visible rows. Live controls use their own bounded inbox. The live router identifies
new tasks and additions even when the terminal is full. A refused inbox delivery keeps the draft.

## What was observed

- For 31, 32 and 33 attempts, the first answer waits at a barrier. Each input path runs twice,
  once with the answer released while the panel is open and once after editing. Delete item 02,
  move 04 behind 05 and 06, then submit a Unicode paste. The server compares every request with
  the expected list, including the last entry. Each case checks the project manifest, terminal
  restoration, child processes and connection targets. Three concurrent repeats passed 57 of
  57 checks. The remaining cases cover Alt+Enter, Ctrl+R, private input, shortcuts and both stops.
- On the XTX a loopback relay held back the first completed response from the real offline server.
  The client refused Alt+Enter at capacity. Once a place was free the same draft joined the tail.
  All 33 requests including the active one got the expected single word. The driver reported
  2,095 MiB before, 23,076 MiB loaded and 2,095 MiB after exit. Context 65,536, Q8 cache,
  effort off, non-streaming. This checks ordering and output only.
- [Eight Rust tests](../../../crates/agent/src/ui/tests/queue.rs) passed in
  [both builds](../../../bench/results/H00-20261216/host-09/queue-tests.jsonl) of the candidate,
  default and native with Blink. The matrix uses empty, one place left and full, with the
  production limit of 32 and a test-only limit of 3. It includes numeric input, command-like
  tasks, palette correction, delayed review and a full live inbox.

## Repeat

Run the same script from the candidate against each pair of binaries. The card run needs
the installed 35B model, no other model process and a free local XTX. The regular CI and
`h00_suite.py` run the scripted cases only.

```sh
cargo build --release --locked --offline -p cli -p server
cargo test --release --locked --offline -p agent -- --show-output
T=target/release    # use ../AMD-Engine-h00-a/target/release for A
python3 -B tools/harness/h00_queue.py "$T/crimson" --out target/queue.jsonl
python3 -B tools/harness/h00_queue.py "$T/crimson" --card "$T/crimson-server" --out target/queue-card.jsonl
```

[13 additional commands](../../../bench/results/H00-20261216/host-09/summary.jsonl) passed.
The selection covers formatting, line limits, Clippy, optional kernels, native/Blink and existing
terminal and H20 regressions. The reference server comparison was skipped and two unrelated
benchmarks were ignored. The PTYs exercise the compiled client on Linux. Real terminal emulators
and their key encodings remain outside this check.
