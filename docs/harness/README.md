# Coding with Crimson

The experimental `crimson agent` command runs an isolated editing session.
The default client talks to one dedicated Crimson process on IPv4 loopback.
Read the [development record](progress.md) for what has actually been tested
and the [benchmark report](results.md) and [measurements](measurements.json) for the frozen inputs and results.

The [restricted release defaults](h00-5/release-defaults.md) apply to scripts and nonempty projects.
The [interactive TUI](../cli-tui.md#use-a-running-server) enables file creation and automatic saving
when both the directory and snapshot are empty. Pass `--mode read-only` to opt out.
Checks require explicit permission. Python preparation, live input and Side processing are opt-in.
Automatic Git actions and conditional repairs remain unavailable.

## Install

Follow the [engine setup](../setup.md) for the Rust workspace and Qwen4
weights. The harness currently targets Linux with procfs, system SQLite
development files, Git, GNU diffutils and util-linux. Local checks and
PDF/DOCX extraction require Bubblewrap with unprivileged user namespaces.
Use Python 3 for unittest and DOCX, Poppler for PDF, Node for node tests
or Make for a test target. Missing isolation causes a check to fail.
The ordinary build requires no Blink weights, network service or account.

```sh
cargo build --locked --release -p server -p cli
target/release/crimson agent --help
target/release/crimson agent doctor
```

Doctor prints build features, a filtered local worker report and any connection
problem. A null engine means the worker is unavailable. Use the stricter
`models inspect` for scripts that need a failing exit status. An installed
sandbox still needs a working namespace policy.

## Choose a local model profile

```sh
engine=target/release/crimson
"$engine" agent models list --offline
"$engine" agent models inspect --profile engine --port 8090 --json
"$engine" agent models doctor --profile messages --port 8091
"$engine" agent models calibrate --profile engine --port 8090
"$engine" agent run --session text --profile messages --port 8091 "Explain memoization."
```

The list shows built-in protocols without scanning the machine. Each port
selects one trusted worker on 127.0.0.1. Start it separately. The HTTP flag
`--profile` is an alias for `--adapter`. Omit both to select by registered
digest or compatible metadata. A saved [model switch](#change-the-model-for-one-session)
takes precedence. Conflicting choices fail. In chat, `/profile` continues to
preview session settings.

Inspection and doctor return JSON. They use worker metadata, health and, for
messages, public template and tokenizer probes. Only explicit calibration
runs six synthetic streamed generations. It can load weights. Run it on a
dedicated worker. The separate `models doctor --probe-json` performs two
synthetic requests. See [step 26](h00-5/step26.md) for what the report measures.
[Adapter guide and supported profiles](h00-5/README.md) ·
[Release decisions and open gates](h00-5/step30.md).

Use `messages` for compatible text chat without a verified tool channel.
A missing template, collapsed system role, incompatible tool history or
unsupported edit stops the request. Inspect the saved task with `agent recall`.
Select a compatible worker before resuming. No remote fallback is attempted.

For engine requests, `--render shadow` compares the original and adapter
payloads before sending one request. A mismatch stops the request.
`--render legacy` selects the original structured payload. Both keep
current validation, permissions, session format and model binding.
Omit the flag for the default adapter path.

## Start a session

On a machine authorized for model inference, choose a free port, check
available memory and run a dedicated server. There is no authentication.
Keep each trust domain in its own process. Avoid another copy on an occupied
GPU. For development in this checkout, follow AGENTS.md and the local safety
protocol before running any GPU commands.

```sh
target/release/crimson-server --host 127.0.0.1 --port 8090 --ctx 32768 --kv q8 --seqs 1
```

In another terminal set DEMO_REPO to the project directory. Keep the session
directory outside it. Pick a fresh session name to capture a newer original.

```sh
engine=target/release/crimson
"$engine" agent doctor --port 8090
"$engine" agent chat --workspace "$DEMO_REPO" --session fix --mode isolated-edit --check python
```

Enter one instruction per line. In a project with an incorrect addition
function, try the following sequence. Use a real path for the attachment.

```text
Fix add in calc.py. Change only calc.py and run the tests.
/diff
/status
/btw Hast du das getestet?
/fork alternate
/pin Preserve integer support.
/attach /absolute/path/to/contract.md
/compact
/context
/recall
/switch main
/tree
/quit
```

The [automated demo](../../tools/harness/demo.py) creates its own project,
asks five more questions before the status check, compares the counters,
restarts the CLI, verifies pins and attachments, then checks the original
branch. Run once per empty destination against a dedicated server on 18971.
The [run log](results.md#reproduction-and-restart-commands) has the guarded commands for this workstation.

```sh
python3 tools/harness/demo.py http target/demo-http
```

Use the same workspace and session for every command in a job. Pass the
permissions again when resuming. Read access is the default.

```sh
"$engine" agent status --workspace "$DEMO_REPO" --session fix --json
"$engine" agent diff --workspace "$DEMO_REPO" --session fix
"$engine" agent cancel --workspace "$DEMO_REPO" --session fix
"$engine" agent resume --workspace "$DEMO_REPO" --session fix --mode isolated-edit --check python
```

Use `run 'your instruction'` for a single turn. Review the diff and evidence
before transferring a file. In isolated-edit mode a separate, explicit command writes to the
original project. The command below **replaces calc.py** if its original
version still matches.

```sh
"$engine" agent apply --workspace "$DEMO_REPO" --session fix calc.py
```

Apply writes one file at a time and never replaces another version of it. The new file
trades places with the current one in a single step. If an editor saved, deleted or
replaced the file in the meantime, or has it open for writing, its version goes back and
the command reports a conflict. Owner, mode, access list and extended attributes stay.
A hard-linked file is refused.

After a process crash the project holds the complete old or the complete new file. `agent status`
shows the open step. Run `agent restore last`, then repeat the apply. A hidden
`.amd-agent-…` file beside the target holds a complete version and is removed by that
apply, unless it contains the work of another program. Then the command names it.
Apply refuses replacement if it cannot lock the directory, check for writers with
a file lease or exchange the files atomically. Use a local filesystem with those
features or review the diff and transfer the changes manually. If a named draft
ending in `.part` already exists, inspect it and move it aside before retrying.
[Checkpoint 2 tests](h00-06/checkpoint2.md) cover these refusals.

The baseline stays frozen. Start a new session after applying. The harness never commits,
pushes or resets Git. [How this was checked](h00-06/user-work.md).

## Controls and evidence

| Control | Behavior |
| --- | --- |
| `--mode read-only` | List, search, read versions and view diffs. Use it for questions. |
| `--mode isolated-edit` | Also allow one exact replacement against a version hash or a new file in an existing snapshot directory. Remains active for the whole invocation. |
| `--edit-handles` | Opt into [read-based editing](#read-based-editing) with local isolated tools. Pass it again on resume. |
| `--close-turns` | Reserve the final request for a [closing report](#closing-an-interrupted-turn) when the agent gets stuck or reaches a limit. |
| `--repo-tools` | Enable [paged search and reads](#paged-search-and-reads) in the local snapshot. Pass it again on resume. |
| `--check python\|make\|node` | Allow the matching fixed command. Python runs unittest discovery, Make runs test with one job, Node runs its test runner. Use `/check` to rerun. |
| `--seconds 900 --tokens 32768 --rounds 32 --per-call 8192` | Defaults per turn. Generation includes thinking. Finite budgets also apply to the role workflow. |
| `--effort off\|low\|high\|xhigh`, `--seed 11` | Without effort the engine chooses its configured default. Medium aliases high on the server. |
| `--json`, `--non-stream` | One schema 1 object with session, branch, commit and data per completed command. Single-command errors exit nonzero. Chat reports an error for the affected line and continues. The default consumes incremental SSE and prints the completed result. |
| `--replay FILE` | Local array of non-streaming OpenAI responses with finish reason and usage. Byte counts estimate prompt size in this mode. |
| `--reference` | Skip automatic status routing, reduction and shadow decisions. For the actual H04 comparison use the frozen H04 binary. |
| `/btw QUESTION` | Known status questions use the state report. At idle, other questions use settled history without tools. During live generation, a [Side question](h00-5/step23.md#live-interaction-and-limits) uses a private fork or waits for Main. Another process waits for the session lease. |
| `/tree`, `/fork NAME`, `/switch NAME`, `/restore ID` | Fork a completed revision, switch branches or restore a revision into the active branch. Use `/restore last` after an interrupted turn. Names use ASCII letters, digits, underscore or hyphen. The role- prefix is reserved. |
| `/pin TEXT`, `/unpin TEXT`, `/recall [ID]` | Keep a condition active, remove it or inspect messages, pins, tests and attachment references at the current or a completed revision. |
| `/compact`, `/context`, `/recall compact [SOURCE]` | Reduce the active history, inspect the token budget or read the exact messages before a rewrite. Omit SOURCE for the latest rewrite or use a source ID from `/context` → `origins`. Recall verifies the archive hash and leaves history unchanged. |
| `/merge NAME [INDEX]` | Preview decisions at the last completed revision. Select a zero-based pin. Use `INDEX@ID` to reject a changed source. Resolve differences with `/unpin` or explicitly select `INDEX@ID keep-both` for compatible instructions. |
| `/diff ID`, `/pick ID@TARGET` | Preview incoming code since the fork and check it in isolation. Requires `--mode isolated-edit --check KIND` for pick. Only a passing candidate changes the isolated tree. |

The check record includes the command, branch, snapshot, status, duration,
bounded log hash and a `tail` of up to 2,048 UTF-8 bytes. If a failure would
fall outside that tail, the view includes an earlier diagnostic and the
final outcome. `[…]` marks gaps. Each stream retains up to 512 KiB of
output in the artifact. When the middle is omitted, `left_out` counts the
missing bytes. A current passing command is evidence only for
that command in the isolated snapshot. Inspect any failures, skipped tests
and output. The model's prose is unverified. A side question about the live
user checkout requires a fresh snapshot. Ctrl+C, SIGTERM, SIGHUP
or cancel stops a running turn and settles a running check. If status lists an unresolved tool, inspect any external effects and
restore a completed ID from tree before retrying. No implicit tool retries.

### Paged search and reads

Default local previews use at most 4,096 UTF-8 bytes. For a long file,
document or path listing, pass `next_start` as `start` when available.
A single oversized line can still be cut. Search shows the area around
a match on long lines. Large search results and diffs show both ends.
The optional repository tools below have their own page sizes.

```sh
"$engine" agent run --workspace "$DEMO_REPO" --repo-tools \
    "Find the Python tests for addition and show the surrounding code."
```

This option works in read-only and isolated-edit sessions. It keeps the
snapshot filters and leaves the external task pipe unchanged. The model
can use the following arguments. All positions start at one.

* `list_files` accepts a path `prefix`. Over 200 matching paths it shows
  counts for subdirectories and lists files at the current level. Supply
  `start=1` for a flat list, then follow `next_start` with the same prefix.
  Each page contains up to 200 paths.
* `search` takes a literal `query` by default. Set `regex` or `ignore_case`
  to true as needed. Both `prefix` and `glob` filter snapshot-relative
  paths. In globs, `?` matches one character, `*` stays inside one path
  component and `**` crosses directories. For example, `src/**/*.rs`
  also matches `src/main.rs`. Set `context` to 0–10 lines on either side.
  Under each path, a colon marks a hit and a dash marks context. One
  matching line counts as one hit. Use `limit` (1–200) and `start` to
  page through hits, keeping the filters fixed. `search` also accepts the
  `path` of `read_range`, one file or a directory, in both search modes.
  An unknown path is reported back to the model.
* `read_range` takes a file `path` and optional inclusive `start` and `end`
  lines. It returns numbered lines and the version for editing. A page
  holds up to 16 KiB, including line numbers. Continue at `next_start`.
  If a single line exceeds the page, use its `artifact` and `next_byte`.
* For a tool artifact, use `read_range` with `path` set to `artifact:<id>`,
  replacing `<id>` with the full returned artifact hash. Here `start` and
  `end` are inclusive **byte** positions. For a long line, pass
  `next_byte` as the first `start`, then follow the artifact's
  `next_start`. Artifact reads confer no edit authority. A file version
  or a hash from another branch alone cannot grant access.

The [H18 measurements](h18.md) cover search latency, prompt costs and
the paired development tasks.

### Closing an interrupted turn

```sh
"$engine" agent run --workspace "$DEMO_REPO" --session fix --mode isolated-edit \
    --check python --close-turns --json "Fix the failing addition test."
```

With `--close-turns`, check `data.status.ending` before treating a zero exit
code as an ordinary answer. A value of `blocked` means the model exhausted
its opportunities to correct an invalid or repeated call. A value of
`budget` means the agent reached a round, time or generation limit. Both
save a completed revision. Review the diff, then use `resume` with the
same options to continue. Ordinary replies omit this field.

Treat exit 0 as a result to inspect. A standalone `agent check --json` also exits
0 for a reported test failure. Require both `data.valid` and `data.passed`.
For a run whose acceptance requires a current passing check, first require the
command itself to exit 0, then apply this filter to its JSON output.

```sh
jq -e '.data.status | .ending == null and .pending == null and
       .current == true and .result == "check passed"' run.json
```

For `agent status --json` use `.data` in place of `.data.status`. A saved
`ending` of `unfinished` can indicate work still in progress or a hard kill.
A handled cancellation records `cancelled`, a broken stream records `interrupted`.
An earlier check can remain current through either event. A check certifies
the tested snapshot, independently of the turn outcome. In Git a changed branch
or commit, including an empty commit, invalidates the proof. Recheck after
upgrading from a build that recorded only the symbolic HEAD or if HEAD could
not be resolved.

The agent rejects an entire invalid group before executing any of it.
It sends feedback for up to two such groups per turn. If the same tool
fails twice with the same evidence, it warns the model once and refuses
another identical attempt. The model can still change its arguments.

The final request has no tools. The agent reserves up to 512 generated
tokens within both token caps, and one fifth of the time limit up to
five seconds. With zero tool rounds or only enough tokens for closing,
it goes straight to the report. An incomplete length-limited reply
contributes usage only. No fragment becomes a message or tool action.

The report states what changed, the current check result, failures and
what remains unverified. Only a current check can support a passing
claim. A task-pipe exit code alone cannot establish one. The model may
select a next step from a fixed list. If the closing reply is unusable
or late, the agent returns the recorded facts alone.

Pass this option again on resume. It leaves role workflows unchanged.
Cancellation, broken transport during normal work and unacknowledged
external effects still interrupt the turn. Inspect pending effects before
restoring an earlier revision.

### Tool responses and interruptions

The [streaming and tool contract](h00-5/step22.md) accepts calls only on
the configured tool channel. A response with two calls that share an ID
is rejected as a group. A later request can use the same provider ID.
Use `call_id` in the session journal to pair a particular call with its result.

After an MCP timeout, a dropped connection or a missing task-pipe receipt,
inspect `/status` and check the target directly. A pending intent can mean
that the operation already happened. Once the outcome is known, use
`/restore last` to return to a complete revision. This leaves any external
changes in place.

### Read-based editing

```sh
"$engine" agent run --workspace "$DEMO_REPO" --session fix --mode isolated-edit \
    --edit-handles --check python "Fix the failing addition test."
```

With this option, the model must first read an existing path with
`read_range` in the current turn. It can omit `version` or copy the
12-character handle. The harness compares the full hash from that read
with the current isolated file. A cached read counts once its result
reaches the conversation. Reads in the same response as a write cannot
authorize it. After changing a file the model must read it again before
another edit. The original checkout still requires a separate `apply`.

* `write_file` takes `path` and `content`. It can create a file or replace
  an existing file up to 16 KiB, including an empty one. Replacement requires
  a single complete, untruncated read in the current turn that remains in
  the prompt. This also applies with `--repo-tools`. For partial reads,
  use `apply_patch`. The normal 1 MiB output limit applies.
* `apply_patch` takes `path` and either `old` and `new` or a `replacements`
  array of up to 32 such pairs. Every match must occur once in the
  original file. Overlapping ranges or a missing match reject the whole
  call. A mismatch reports the current handle, match count and failing
  pair number. For zero matches, up to three nearby lines are suggestions
  only. Whitespace still has to match exactly.

The option leaves read-only sessions and task pipes unchanged.

### Recover or combine branches

The harness records complete tool groups, takes a snapshot before a risky
group and saves the full history before compaction. A fork shares a
completed revision until its first change. In `tree`, `heads` lists branches
at that revision. `unfinished` lists branches that can recover there.
`parents` links completed revisions and the source of a merge, pick or
restore. `parent` points to the preceding raw event.

If a process stops during a check, inspect `status` for `pending` and
`last_completed`. Resolve any external effects first. Run `restore last`
to append a fresh revision from that completed state. If the current state
is damaged, use standalone `tree`, `recall ID` and `restore ID` with an
intact retained revision. The harness verifies referenced files, attachments,
archives and evidence before changing the branch. A lost read cache entry
can be recomputed. The backend receives the logical messages afresh.
By default the worker starts with an empty GPU cache. A local native
session can also use an [optional checkpoint](#native-checkpoints).

For example, after switching back to main, preview the other branch with
`/merge alternate`. If it reports source 42, `/merge alternate 0@42`
selects its first decision with its original source. Checks from another
branch remain historical. Use `/diff 42` separately to inspect code changes.
The preview prints a command such as `/pick 42@51` for target revision 51.
The command refuses a stale target, conflicting file versions or deletions.
It preserves target-only edits and checks the combined snapshot. Review
`accepted` and the check record. Only the separate CLI `apply` command
can write a project file.

### Change the model for one session

Start the target on a trusted local port first. On an existing session, inspect
the destination, capability changes, input budget and cold prefill estimate.
The first command sends only discovery and public protocol probes. The second
authorizes sending this session's conversation, tool schemas, results, pins and
supported attachments to that local endpoint for rendering and future turns.

```sh
crimson agent model-switch 8091 --session demo --dry-run
crimson agent model-switch 8091 --session demo --apply
crimson agent chat --session demo
```

In chat use `/model-switch 8091` for the preview and `/model-switch 8091 --apply`
to commit. Add `messages` after the port for a compatible text server that
doesn't advertise its protocol. Use `/model` to see the destination and epoch.
`/switch NAME` still changes history branches. All branches use the same
model selection, even after a restore.

Only numeric loopback ports are accepted. A changed identity requires another
explicit switch. Reopen without a backend override. If the context will not
fit, run `/compact` on the old model or reduce `--per-call` and preview again.
An unresolved tool effect stays blocked. Inspect `/status` before recovery.
The agent never unloads a shared HTTP worker. On a constrained card use a
private native source or manage the server's allocation separately.

With `AMD_H20_LIVE=explicit` in the TUI or `chat --events`, submit the apply
command during a job to switch at the next safe boundary. Preview while idle.
STOP cancels the transition and keeps the job locked. Check `/live-plan`
for outstanding inputs. A private worker interrupted after release can stay
asleep. Resume it explicitly with `/wake` before starting more work.
See [step 25](h00-5/step25.md) for recovery, scope and tests.

### Local control

Use `crimson agent status --offline --diagnostics --workspace "$PROJECT"`
on an existing non-Git workspace. Direct evidence questions such as
“Did you test it?” also work. Offline mode refuses general agent tasks,
remote providers, child processes and Git workspaces, and names the reason.
The server option of the same name [means something else](../setup.md#offline-operation-and-storage).
Leave the agent's out for local inference. Direct status bypasses backend setup, even
with the native backend selected. It checks the current branch, saved revision,
artifact, Git HEAD and live workspace against the corresponding base or
isolated tree. A missing proof or changed workspace yields unverified.
Re-run the check to establish evidence for legacy records without HEAD data.

Diagnostics go to stderr separately from the result. A direct status reports
zero model work. An agent completion reports numeric token and queue fields
from the reply, whether this request compacted history, and any controller
fallback. Its agent count describes the individual completion. Unknown
counters are null. Keep ordinary output private.

`crimson cache clean` previews only. Add `--apply` to remove inactive,
verified read memos and recognized interrupted writes. This command never
expires history. Linux checks pinned directories, writer and reader locks,
owner, filesystem identity, private permissions, link count, a user xattr,
the memo digest and an exclusive file lease. Busy files, missing markers,
links and unsupported leases are skipped. The attachment list may lag
uncheckpointed SQLite events. All durable objects stay protected.

Publication requires space for the entire new file beside the old one.
Private files use exclusive creation, a marker, sync and same-directory
publication. A session writer reports recognized partial writes at startup.
Use a private local Linux filesystem with user xattrs and locking. Older
unmarked snapshots can be read but automatic replacement is refused.
A crash before tagging or in the final rename window can leave an unknown
file. Inspect it manually. These checks assume a trusted account and no
hostile same-user process racing directory mutations.

### Session retention

By default all revisions stay on disk. Close chat and use a standalone
command to estimate reclaimed bytes. These examples only preview cleanup.

```sh
"$engine" agent gc --workspace "$DEMO_REPO" --session fix
"$engine" agent gc --workspace "$DEMO_REPO" --session fix --keep 20
```

Without `--keep`, collection preserves all completed revisions. A positive
`--keep N` retains the newest N completed revisions per branch plus the
initial snapshot, branch heads, fork points, recovery points, pin sources
and sources of retained merges, picks and restores. Tool rounds and
pre-compaction snapshots count as revisions. Inspect `expired_commits`
before adding **`--apply`** to the same command. This permanently expires
those revisions. The command recomputes its plan under a lock, so preview
again after any intervening changes. No background job runs.

The collector counts references across branches and verifies retained
objects before recording expirations. It then removes unreferenced, marked and inactive objects.
Legacy unmarked files stay in place. Since format 6, `unused_bytes` includes
`reusable_bytes` for packed payloads. SQLite may reuse that space internally.
The size of the database on disk may stay the same.
After interruption, repeat the preview to find any remaining unused objects.
Expired rows remain in `tree` with `retained: false`. SQLite keeps the event
log, including instructions and tool metadata. Collection cannot erase a
session's history for privacy purposes. `/clear` deletes nothing either. To remove
the text, end the session and delete its directory. A new session and `/clear` print
the path, `crimson storage` lists what each kind of file occupies.

**The first write upgrades an older session to history format 7.** Older clients refuse
that format. Before the upgrade the agent keeps the database as it was in
`history-vN.sqlite` beside it and prints the path. Reading commands never upgrade.
Existing inline revisions and loose objects stay readable. New state roots,
message links and shared fields go into the same SQLite transaction as the event.
Workspace objects, evidence, archives and attachment files remain separate.
The hashes still identify the original bytes. Use `agent recall` or the
[verified history reader](../../tools/harness/session_state.py) to resolve them.

To check a closed session without running a model, use the same project path
and session name as before. The first command is read-only. The second keeps a
checked backup and upgrades only if necessary.

```sh
crimson agent migrate --workspace DIR --session NAME --dry-run
crimson agent migrate --workspace DIR --session NAME --apply
```

Format 7 adds a [typed event and task journal](h00-5/step21.md) alongside
the existing objects. A repeat verifies the current format. Inspect any
`open_effects` before continuing. A tool with an unknown outcome is never
retried by migration. In case of missing source text, damaged references or
a newer format keep the original and use the matching client or a known
good backup. The complete session still contains unencrypted private data.

#### Going back to an older client

Format 7 starts at step 21. A saved model switch requires step 25 or
later to enforce the binding. Rendering with `--render legacy` leaves the
database at format 7. A new format 7 session without an earlier copy
cannot be downgraded. Use a matching client.

For the format 6 fallback `h00-b-rc2`, stop all clients and check that no
tool or Apply operation needs reconciliation. Decide whether to return to
the state **before** migration. B cannot see subsequent turns. Rollback
does not undo file changes or other external effects. Verify the workspace
before continuing, especially if it changed after the copy was made.

Use absolute paths. Set `SESSION` to the closed session directory, `COPY`
to the exact backup **filename** reported by the upgrade (there may be
multiple copies), and `RECOVERY_ROOT` to a private directory on the same
filesystem outside the session store. Allow space for a second complete
session. Keep the original with its objects and SQLite side files together.

```sh
set -eu
umask 077
: "${SESSION:?}" "${COPY:?}" "${RECOVERY_ROOT:?}"
test -s "$SESSION/$COPY"
test -s "$SESSION/history.sqlite"
safe=$(mktemp -d "$RECOVERY_ROOT/rollback.XXXXXXXX")
printf 'Original session in %s/original\n' "$safe"
mv -T -- "$SESSION" "$safe/original"
cp -a -- "$safe/original" "$SESSION"
mkdir "$safe/unused"
for name in history.sqlite history.sqlite-wal history.sqlite-shm history.sqlite-journal; do
    if test -e "$SESSION/$name"; then mv -- "$SESSION/$name" "$safe/unused/"; fi
done
cp -p -- "$SESSION/$COPY" "$SESSION/history.sqlite"
```

From the **same workspace** and agent home, use the old executable for
`agent recall --session NAME --json`, `agent tree --session NAME --json`
and `agent diff --session NAME --json`. Compare the last turn, active pins,
attachments, test evidence and edit before writing. On any failure stop.
To reopen the newer line, close B, move its whole directory to a fresh
location and move `$safe/original` back to `$SESSION`. Reopen with the
new client. Keep both lines separate. Collection traces protected
`history-vN.sqlite` copies. A renamed database alone is outside that
protection. The [rollback test](h00-5/step30.md#rollback) exercises both
B clients with a synthetic session.

#### Damaged sessions

If `history.sqlite` is missing, empty or damaged while other data of the session exists,
every command stops and changes nothing. The message names the file. Put a copy of it
back, or move the directory away to start again. Single damaged revisions can be left
with `restore ID`. [How this was checked](h00-06/session-store.md).

### Live interaction

[H20](h20.md) describes the versioned pin format, experimental live input,
the opt-in single-worker side path, fixture tests and outstanding hardware
checks. Read new sessions with this build or the updated history reader.
The [R9700 follow-up](h20-r9700.md) covers replay parity, independent
receipt ordering, live tool and decode demonstrations, resource recovery
and the remaining acceptance failures.

### Round timings

The [format 7 follow-up](h00-5/h19-followup.md) measures the default client
and an optional way to start Python during the first model request. With
`--check python`, set `AMD_AGENT_PREPARE_PYTHON=1` to try it. This starts
a disposable Bubblewrap process even on eligible turns that never call
`run_check`. It waits for dispatch before discovering tests. The default
keeps ordinary CPython startup and avoids this extra work on text turns.

The [H19 measurements](h19.md) use the same local timing records available
in a normal agent session. With the session closed, run this query against
its `history.sqlite` to see each request, including tool and storage time.

```sql
SELECT e.seq, e.branch, json_extract(e.data, '$.turn_id') AS turn, t.data
FROM events AS e LEFT JOIN round_timings AS t ON t.seq = e.seq
WHERE e.kind = 'request' ORDER BY e.seq;
```

`wall_ms` covers the round through its last state write. The durations
under `ms` are exclusive. `tool` excludes check staging and state writes.
When `server_timed` is false, the client leaves the whole completion wait
in `transport`. A missing row can indicate an older request or a writer
that stopped before recording its timings. The timeline is diagnostic
and never enters the conversation.

### Repeated requests

Local reads use the snapshot and attachment cache. Equivalent default and
explicit line ranges share one entry. Within a turn, repeated `run_check`
requests reuse the previous result until a successful edit. This includes
failed and timed-out checks. A timeout stays unverified. Use `/check` for a
fresh run. A reused response keeps the original evidence ID.
When the same writer runs a fresh check of the same snapshot, it can reuse
the private copy after verifying the file names and contents. A changed
snapshot or an unexpected entry causes a new copy. Each execution still
uses a fresh isolated process with a read-only workspace.

In the benchmark task pipe, successful reads and searches can be reused
within a turn until any patch or terminal attempt. A terminal exit of 124
is treated as a timeout. The agent skips an exact repeat until a different
terminal command or a patch intervenes. Inspect partial effects before
retrying. The pipe assumes a single writer and cannot detect changes by
background processes. It never replays a patch or reports a skipped command
as successful.

Each request retains its tool response ID. The `tools` counter counts
executions. The `reused` counter and `tool_reuse` events include cached
responses and skipped timeout retries. These still consume model rounds.

### Repeatable prompts

Use `--stable-tool-results` on each agent invocation to keep check
timings out of new model messages. For example, run
`crimson agent run --check python --stable-tool-results "Check the tests"`.
The switch defaults off. It leaves existing history intact, so start a
fresh session for comparisons.

With the switch enabled, assistant calls and tool replies use matching
IDs based on the turn, round and position. The pipe and audit log still
use the original IDs. Fresh and reused checks keep their verdict and
diagnostic text. The model sees neither raw log hashes nor check times.
Status and the evidence log retain both. The task pipe omits timing
metadata while preserving command output, including any timestamps
printed by the program. See the [H14 comparison](h14.md) for the scope
of the same-seed result.

## Files, media and memory

* The first write opens a filtered snapshot of current files, including
  dirty tracked and nonignored untracked source. The allowlist in
  [workspace.rs](../../crates/agent/src/workspace.rs) excludes hidden paths,
  common sensitive names, generated directories, links and nested repos.
  Limits are 20,000 UTF-8 files, 1 MiB per file and 64 MiB total. This filter
  cannot detect every embedded secret. Only use a reviewed project.
* Checks materialize a read-only copy at /work. They have /usr, isolated
  devices, proc and bounded temporary space, no host home, host sockets,
  credentials, GPU or network. A check gets a 60 s wall limit, per-process
  resource limits and 512 KiB per output stream. Builds requiring writes to
  the checkout or extra dependencies may fail. Use a dedicated external VM
  for hostile projects. Benchmark actions run inside the task environment.
* Repeated `--attach FILE` and `/attach FILE` copy explicit local inputs.
  Up to 12 items, 8 MiB each, 16 MP per image and 24 MiB combined image
  bytes per prompt. PNG/JPEG require a matching server or native
  `--mmproj FILE`. Documents use bounded previews, numbered read ranges
  and literal search. PDF extraction keeps page markers up to 64 pages.
  DOCX preserves block labels and tab-separated cells. Scans need external
  OCR. There is no automatic claim of full-document coverage.
* SQLite WAL and hashed blobs live at
  `$AMD_AGENT_HOME/<project-hash>/<session>` or under
  `~/.local/state/amd-engine`. Protect this directory like the project.
  It contains plaintext instructions, source, attachments, outputs and
  revisions. Raw model thinking is discarded. There is no automatic upload,
  training or garbage collection. Use [session retention](#session-retention)
  or archive the entire closed session. Keep the database, WAL and
  objects together. Removing individual objects can break several branches.
* Calls use the backend's per-sequence window. The normal agent reserves
  the completion (including thinking) and another 1,536 tokens for a tool
  reply. It counts the rendered template with schemas and media before
  generation. New attachments stay with the next user message across
  turns. Older sessions without attachment positions use the latest user
  message. See [context compaction](#context-compaction).
* For a slower CPU or less RAM use one slot, no optional weights, no
  overlapping reads, a smaller supported context and a modest per-call cap.
  The bundled IQ4_NL table alone maps 10.73 GiB. See [smaller cards](../setup.md#smaller-rdna3-cards)
  for host expert placement, which trades VRAM for host RAM and PCIe work.
  Check the effective slot window and cache budget in doctor before use.
  Do not assume a 262K window or two slots will fit.

## Context compaction

`/context` reports the last input, reserve and free space in tokens. The
stages are `warn` at 70%, `prepare` at 82% and `reduce` at 92% of the
usable window. The agent tries up to three candidate prompts. After a
cache hit on the same backend it leaves earlier history intact while the
input fits, though it may shorten a new tool result. On overflow it tries
a recent suffix first and stops at the first fitting reduction. Without a
warm cache it aims for 60% occupancy. Failed automatic probes leave a
fitting original prompt usable. Explicit `/compact` accepts the first
validated reduction and reports validation failures.

On the verified Qwen4 tokenizer, probes can reuse unchanged text through
a complete message boundary. This saves tokenizer work. The model still
needs to prefill from the first changed token. Before `/context omit KEY`,
`/context results` shows how much message text follows each tool result.
Those bytes exclude template overhead, tool arguments and attachments.

User messages and pins stay verbatim. Calls and results stay together,
and incomplete groups block a rewrite. Long logs keep the outcome,
artifact links and a diagnostic where available. Older read-only results
can leave the active view. The agent extracts marked decisions and open
steps from long answers. As a last resort it can omit other older
answers and actions. Use `/pin` for essential requirements. If protected
input alone exceeds the window, lower `--per-call` or split the task.

Each rewrite saves the full prior history. To verify an excerpt, take its
`source` from `origins`, run `/recall compact SOURCE` and look up the
zero-based `original_index` in `messages`. For an explicit history question
in English or German the agent can quote one matching assistant line
beside the question. It checks the original archive and token budget first.
The quote is temporary and its source appears under `recall`. Matching
uses keywords and can miss unmarked decisions. A question such as
“What did we decide earlier?” can retrieve the latest marked decision
from an excerpt, including one in the preceding assistant answer.

Under `last`, `common_prefix` compares the old and new rendered tokens.
`lost` counts the old suffix after their first difference. `cache_before`
and `cache_after` describe the last reply before the rewrite and the first
reply after it, when available. They separate actual reuse, matching
tokens processed again and server evictions. Text categories and the
cost of a future full prefill are estimates. Check `prefix_estimated`
for replay, multiple images or ambiguous image pads. See the
[five-cycle XTX comparison](results.md#h07-reversible-context-compaction).

## Opt-in paths and rollback

```sh
cargo build --locked --release -p cli --features native
target/release/crimson agent chat --workspace "$DEMO_REPO" --backend native --ctx 32768 --kv q8 --seqs 1
```

Stop the dedicated HTTP instance first. Native uses the same server router
and engine worker without a listener. Logical history survives restarts.
The worker owns the live cache. Missing state is rebuilt by replay.

### Native checkpoints

For repeated local text sessions, add `--checkpoint` each time you want
to read or write the cache. Use the same workspace, session and engine
options on restart. For example, run this twice with a follow-up question
on the second invocation.

```sh
target/release/crimson agent chat --workspace "$DEMO_REPO" --session demo \
  --backend native --ctx 131072 --kv q8 --seqs 1 --checkpoint
```

Only local native `run`, `chat` and `resume` accept this flag. Only the main
branch updates the file. One text slot with active MTP is supported.
An empty worker can reuse a completed prompt up to its last token, which
is evaluated again. SQLite remains the source of messages, tool pairs and
branch state. The file contains the exact prefix IDs, recurrent state,
positions, KV including pooled keys and the matching MTP state. An existing
live or parked conversation takes precedence.

For greedy text requests with tools, batched prefill requires the same
batch boundaries as a cold start. The writer records the actual chunk
ends and chooses the last complete chunk with a settled checkpoint.
The final partial batch is replayed since extending it changes the arithmetic.
The same cold-plan check applies to disk and in-memory reuse. Old formats
and incompatible plans fall back to replay.

For a 512 Ki context use `--ctx 524288 --experimental-context --kv q8 --seqs 1`.
The worker still checks the model and memory placement. Add
`--checkpoint-min N` to skip saves below N input tokens or
`--checkpoint-read-only` to keep a published state unchanged during replay.

For batched greedy tool prompts, `--checkpoint-replay-ms 635` opts into
incremental saves. The harness estimates the cost of replaying the suffix
at 500k on the XTX. It sets a token interval from the requested time.
After the base is durable, short additions accumulate until the interval
is reached and another complete batch is available. The next publication
after four deltas replaces the base. Other sampling modes retain full saves.
Reads automatically follow verified deltas and stop at the first missing
or incompatible generation. See [measurements and commands](restart-long.md).

Treat `native.ckpt` and `native.ckpt.1` through `native.ckpt.4` beside
`history.sqlite` as sensitive, unencrypted
local data. The session writer replaces it atomically via a private sibling
file. Allow space for both files during replacement. The 16 GiB file
ceiling covers the largest supported Q8 context. The temporary host buffer
is charged to the cache budget. Tiered K/V uses the existing host planes.
The worker checks format version, executable, model
contents, engine configuration, device, exact prefix, size and SHA-256
before restoring. Reading all model shards at startup and rewriting a
checkpoint after a successful completion can be expensive.

Inspect `/context` under `cache.checkpoint` for load and save results,
bytes and times. A miss, incompatible layout, unsupported mode, damaged
file or staging budget refusal leaves logical replay available. GPU copy
errors stop the worker. Omit the flag to disable both reads and writes.
You can remove the base and delta files while the session is closed. See the
[local restart checks](results.md#h09-native-checkpoints-and-resources).

### Four-role checks

Use `swarm` for serial execution or `swarm2` to request a second slot.
Both require `--mode isolated-edit` and an approved `--check`. The chat
forms are `/swarm TASK` and `/swarm2 [--feature] TASK`. For example, on a
disposable Python project with an addition bug and the HTTP server running,
use the same workspace and session for every command.

```sh
cli=target/release/crimson
"$cli" agent swarm --workspace "$DEMO_REPO" --mode isolated-edit --check python \
  'Fix integer addition in calc.py and add a unittest in a new test_calc.py'
"$cli" agent diff --workspace "$DEMO_REPO"
```

The host freezes the isolated file tree and checks for external edits at
entry and again before integration. P defines the contract. A changes
production files and B adds independent tests from the same base. Each sees
the original files. C reviews the contract, combined diff and test evidence
on the merged tree. C and P must both approve. The host reruns the check
on that exact candidate before publishing to the isolated branch. Nothing
is applied to the live checkout. An edit changes the snapshot ID and makes
earlier evidence historical. Check `status.current` before using it.

For a bug, B's tests must fail on the original code and pass on the
candidate. For a feature, use `swarm --feature TASK` or
`swarm2 --feature TASK`. A valid passing baseline is allowed. With
`--check python`, the host matches verbose unittest case names in B's new
modules, checks that a new case ran and verifies that reproduced failures
pass in both later checks. Use discoverable modules and ordinary test
methods. Make and Node provide suite-level results only. These are
internal checks. A timeout, conflict, failed check or veto discards the
candidate. Inspect the event history with `tree`.

To change the assignment while roles are working, run `agent status`
in another terminal. Use the reported `workflow` number in the second
command below. The correction stops this workflow, preserves the previous
tree and pins the new instruction. Review active pins and start a fresh
workflow when ready. An old ID cannot change a newer workflow.

```sh
target/release/crimson agent status --workspace "$DEMO_REPO" --json
target/release/crimson agent correct --workspace "$DEMO_REPO" "$WORKFLOW" \
  'Keep the existing public signature'
```

P runs first on one slot. A second requires two full KV windows, at
least four available CPUs, active parking and room for resident host KV,
active checkpoints and a replacement during restore. The gate uses the
larger of that estimate and the observed cache peak, leaving 8 GiB of host
headroom. Unknown capacity or a refused park keeps execution serial.
Use `--backend native --seqs 2` or a two-sequence HTTP server with
`swarm2`. Only A and B share a scheduling tag. Inspect `report.width`
for admitted concurrency, `report.shared_windows` for actual paired work
and `report.parent_return` for P's first completion after C. Zero windows
means no observed shared decode. A null count means the lane totals
disagree. A restore with `retained=false` consumes the source. The
[H10 controls](results.md#h10-independent-checks-and-corrections) support
keeping the single agent as default.

### Other experiments

* Build the CLI with `--features native,blink` and set
  `AMD_DECISION_ASSETS=runs/decision/assets` to try
  `--shadow runs/decision/harness-h11/diagnostic`. Use a matching engine
  with `--hash-weights` for the template, primary and host table identities.
  An eligible user turn initializes the CPU worker once per CLI process.
  An explicit `doctor` probe can also initialize it. The proposal stays
  in local history. A `decision` event with `fallback: true` means the
  run took the default path without a usable observation. Reload the CLI
  after correcting the bundle. Explicit effort, server reasoning budgets,
  fixed evidence rules, automatic resumes and role prompts bypass scoring.
  See [H11 results](h11.md) and the [decision guide](../decision/README.md).
* In local chat, `--draft-context` prepares messages in memory for
  `/draft TEXT`. Independently, `--draft-prefill` enables private warm-up
  on the native backend only. A warm-up spends up to one discarded sample
  outside the turn budget. It skips direct status answers, explicit reruns
  and prompts that need compaction. No tool runs before submission.
  Use `/draft NEW TEXT` to replace a draft. Send `/submit` alone to accept
  it. A new nonempty line during warm-up cancels the old request unless
  that line submits it. A changed session head invalidates the draft. A changed
  worker fingerprint or prompt token requests a cold session. Measured
  prefill savings must cover one decode before another warm-up. Terminal history and process inspection are
  outside the harness.
* `--tool-overlap` can run two confirmed, uncached local `read_range`
  calls on different paths together. Results keep their original order.
  All three switches default off. Omit them to return to serial execution.
* Omit the agent subcommand for the original CLI. Rebuild with
  `cargo build --locked --release -p server -p cli` to omit both optional
  features. Leave AMD_AGENT_BINARY unset for the existing Python adapters.
  Keep private evaluation on the [independent operator](../decision/operator.md).

## Public coding checks

See the [paired HumanEval and MBPP comparison](results.md#public-coding-comparison)
for the scope, scores and [reproduction commands](results.md#run-the-public-coding-checks).
This check uses new offline Docker workspaces and graders with an HTTP
model server. It never imports scores into the decision training data.
The [H12 comparison](h12.md) covers separate time and token limits,
HTTP and native editing, Swarm and a controller in shadow mode.
It includes the original failures and a separate empty-file regression
check. Use the [operator runbook](../decision/operator.md) for private
evaluation.

The [H13 failure census](h13.md) covers recorded public and training
runs. Use `python3 tools/harness/census.py --markdown` to print the
tables from local records or omit the flag for JSON. This host-only
report requires the [archived inputs](results.md#h13-failure-census).

For new comparisons use the [H15 paired checks](h15.md). The Python
runner launches the Rust agent and CLI against one fixed Rust server.
`quick` covers four tasks with local and pipe tools, `local` covers
20 public tasks and `gym` covers 19 pilot training tasks. Use
`--plan` to inspect the selection and order without running inference.
The [offline gate](../../tools/harness/gate.py) verifies the saved
evidence and reports paired changes. Its separate timing check uses
four independent calibration runs.

## CPU checks

```sh
./check.sh --offline --locked
cargo test --release --locked -p cli -p agent --features cli/native,cli/blink
python3 tools/harness/test_cli.py -v
python3 -m unittest tools/harness/test_quality.py
python3 tools/harness/constrained.py
```

Process tests need loopback sockets and user namespaces. They do not load
the model. The [phase matrix](progress.md) records the remaining limitations.
