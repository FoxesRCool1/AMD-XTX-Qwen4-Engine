# Step 21 · Portable sessions

[Work list](../../../todo/2026-12-16-h00.md) · [Results](../../../bench/results/H00-20261216/step21/results.md) · [Raw cases](../../../bench/results/H00-20261216/step21/cases.jsonl) · [Evidence index](../h00-06/evidence.md)

## Migration and recovery

From the same workspace and with the same agent home, replace `NAME` with an existing session. Close the old client first.

```sh
crimson agent migrate --session NAME --dry-run
crimson agent migrate --session NAME --apply
crimson agent migrate --session NAME
crimson agent recall --session NAME --json
```

The default is a dry run. The report includes both formats and the number of events, expired revisions, branches, unresolved effects and plan revisions. An upgrade prints the backup path. Repeating the operation checks the current generation and reports `changed=false`. Regular first writes use the same migration. Neither inspection nor migration starts inference or executes a plan. Allow space for a full database copy, new index pages and the WAL. Full verification walks historical states and can reread shared lists many times on a long session.

* On a failure leave the directory intact. After freeing space, run the dry run and retry. A session with a newer version requires its own client. A diagnostic identifies an event or message that has only token IDs and no reconstructible text. The importer refuses to publish a partial transcript.
* For a pending effect inspect the workspace, external result and `agent status`. Migration never guesses whether the effect happened. After reconciliation, `agent restore last` returns the session to its last complete revision. This cannot undo an external effect.
* To return to the previous client follow [the rollback instructions](../README.md#going-back-to-an-older-client). Keep the entire closed session directory. A database copy alone lacks the loose objects. Collection traces protected backup databases with their own packed tables.

## What survives

[Schema 7](../../../crates/agent/src/session/schema.rs) keeps the original event sequence, branch heads and SHA-256 object names. Step 07's synced SQLite copy includes the WAL and format 6 packed objects. A single immediate transaction builds the new tables, reads them back and publishes the version. An exception rolls back both tables. An already expired revision keeps its event and expiry. Import never restores collected content.

* The [journal](../../../crates/agent/src/session/portable.rs) uses stable session-local sequence numbers and parent links. Each version-1 entry binds the original row and immutable state key to its role, author, visibility, trust, live job and plan revision. Unknown historical associations stay null. Text and exchanges use transcript positions. Attachment and memory entries identify objects, pins refer to the revision ledger, evidence to the tests and calls to the event with the corresponding ID. The original task, open questions, tool outputs, base and edited tree remain in their original records. No second copy of free text, credentials, private reasoning or debug requests goes into the portable index. Only dialog fields are restored from legacy messages. **The session folder and backups are private and unencrypted.** Never share them as a sanitized export. Checksums detect corruption and provide no authentication against an attacker able to replace the entire database.
* The [audit](../../../crates/agent/src/session/portable/audit.rs) checks ancestors, heads, links, object hashes, snapshots, tool groups, pending IDs, active pins and sources. It checks extractive memory against its archive, source revision, original position, role and ordered text fragments. Check validity still depends on the actual branch, checkout and evidence. `/clear` resets message positions so a later question receives the retained active pins again.
* [Plan revisions](../../../crates/agent/src/session/portable/plans.rs) record dependencies and outcomes atomically with the existing live plan. Invalid graphs and changed plan content fail verification. Resume retains the stopped-job, branch and unresolved-action checks. A recorded approval is historical. Session migration grants no authority to edit, execute tools or transmit data.
* Reopening builds the template and counts again. Media expands from stored objects. A changed or unknown binding drops the prior cache cost estimate. Native checkpoints remain subject to the existing [binary, weights, configuration, device and prefix checks](../../../crates/server/src/engine_worker/snapshot.rs). Migration does not load or delete checkpoint files. Runtime token arrays, sampler, GPU and recurrent handles are absent from the portable index. File read memos are scoped to workspace content and attachments. Recall searches the stored words. There is no persisted session embedding index to transfer.

## Scope of verification

Six old fixtures cover formats 2, 3, 4, 4 with the H20 pin book, 5 and 6. The CLI suite also simulates format 1. The [fault matrix](../../../bench/results/H00-20261216/step21/faults.jsonl) uses real local processes and intercepts changing system calls before and after the operation for kills, and on entry for errors. Each retry compares old events and one journal row per event. This covers process death and simulated filesystem errors. Physical power loss was outside the test.

The [reopen test](../../../tools/harness/h00_21_reopen.py) stops the old fixture server and removes the original attachment file before importing. A second loopback server uses different rendering and counts characters instead of sampling every fourth byte. Two new live turns produce four plan revisions and one binding change. These are CPU fixtures. Golden rendering uses the installed 35B tokenizer. No new GPU generation or model quality claim is part of this step. The [Golden comparison](../../../bench/results/H00-20261216/step21/golden.json) admits only the allocation reported by `/clear`. An early build exposed the binding in public context output. The final build keeps it internal.

## Repeat

From the project root use the saved step 20 CLI and its Golden output. The historical working tree included uncommitted changes. The frozen v6 fixture was recorded once with `python3 -B tools/harness/h00_store_fixtures.py target/step20/candidate v6`. The process observer needs permission to trace its own children. The model-free CI runs the fast import suite.

```sh
set -e
out=target/step21
mkdir -p "$out/old"
cp target/step20/candidate "$out/old/v6"
cargo build --offline --locked --release -p cli
cp target/release/crimson "$out/verified"
export HARNESS_CLI="$PWD/$out/verified"
python3 -B tools/harness/h00_21_verify.py "$HARNESS_CLI" >"$out/cases.jsonl"
python3 -B tools/harness/h00_21_reopen.py "$out/old/v6" "$HARNESS_CLI" >>"$out/cases.jsonl"
python3 -B tools/harness/h00_21_faults.py "$HARNESS_CLI" "$out/old" "$out/faults.jsonl" >"$out/faults.log"
tail -n 1 "$out/faults.log" >>"$out/cases.jsonl"
python3 -B tools/harness/h00_golden.py "$HARNESS_CLI" --compare bench/results/H00-20261216/golden-a.json --write "$out/verified.json"
python3 -B tools/harness/h00_21_report.py target/step20/candidate.json "$out/verified.json" >"$out/golden.json"
python3 -B tools/harness/h00_21_report.py "$out" >"$out/results.md"
cargo fmt --all -- --check
tools/lint-lines.sh
git diff --check
ruff check tools/harness/h00_21*.py tools/harness/h00_store*.py
ruff format --check tools/harness/h00_21*.py
cargo clippy --offline --locked --workspace --all-targets -- -D warnings
cargo clippy --offline --locked --release -p agent -p cli --features agent/native,agent/blink,agent/h20-demo --all-targets -- -D warnings
cargo test --release --offline --locked --workspace --exclude reference
cargo test --release --offline --locked -p agent --features native
python3 -B tools/harness/test_h00_storage.py -v
python3 -B tools/harness/test_h00_boundaries.py
python3 -B tools/harness/test_h00_architecture.py
python3 -B tools/harness/test_cli.py -v
python3 -B tools/harness/h00_live_safety.py "$HARNESS_CLI" --out "$out/live.jsonl"
python3 -B -m unittest discover -s tools/harness -p 'test_h19.py' -v
python3 -B -m unittest discover -s tools/harness -p 'test_h20*.py'
```
