# CLI backend contract

The opt-in Rust terminal, line chat and JSON modes use the same [Chat dispatcher](../crates/agent/src/chat.rs). The terminal consumes observations and submits commands. The Harness owns jobs, history and evidence. The worker owns inference and device resources. See [integration pending](cli-integration-pending.md) for missing capabilities.

## Existing interfaces

| Consumer | Source | Data and ownership |
| --- | --- | --- |
| F5, model and profile views | `Backend::config`, GET `/v1/models` | `data[0].id` and `data[0].meta.engine`. The client requires numeric `seq_ctx` and displays optional `seqs`, `profile`, KV, MTP, checkpoint, host cache and decision metadata when present. A failed refresh clears cached capabilities. |
| F3 and admission | POST `/apply-template`, POST `/tokenize` | Count the actual request using [native Qwen4 tokenization](server.md#native-qwen4-tokenization) when available. The Harness runs `context::fit` and `Job::compact`. Category costs are estimates. Skill cost is included in system cost. MCP delta compares prompts with and without its schemas. |
| Chat, F4 and F7 | POST `/v1/chat/completions` | The existing wire decoder accepts JSON or SSE. Only public text reaches the transcript. Tool arguments and effects stay under Harness validation. Usage comes from the decoded reply. |
| F2, history and proof | `Store`, `State`, `Store::status` | Open the index projection for a status question during work. Revalidate positive evidence against the current branch, revision, artifact and workspace. Display stale proof as historical. F7 labels the proof as a snapshot at open. |
| Swarm | `Job::swarm` and its returned report | The CLI forwards a reviewed task, consumes role events and reads the final workflow, width and check. It times the whole operation on a live backend. The Harness chooses width, roles, checks and integration. |
| Cancellation | Harness cancellation file and recovery | Esc closes a panel first. Ctrl+C requests cancellation during a job. A correction requests stop and queues the new instruction. Previously committed effects remain subject to normal recovery. |
| Private native worker | POST `/sleep` or `/resume`, GET `/health` | Only an explicit user command on the private native adapter can use these controls. Sleep saves a revision first. Wake checks readiness and does not promise a loaded model. HTTP and replay refuse these commands. |

The default engine adapter requests `chat_template_kwargs.native_qwen4` from workers
that advertise it. An explicit `false` keeps compatibility mode. Legacy and shadow
rendering preserve the original request. A change to the capability invalidates
the binding. Older workers and the messages adapter keep whole-string counting.

The Harness sends structured messages to `/tokenize` for native counts without
prefix reuse and for requests with images. For text prefix reuse it checks the
preview bytes, all segment ends and permissions. An exact prefix can be followed
by separately tokenized new segments. The server receives the structured chat
for generation in either case. The Harness still checks reported prompt usage.

## Provisional CLI adapters

[Events](../crates/agent/src/events.rs) carry a schema 1 envelope. The in-process feed is bounded to 64 rows. JSON lines from `--events` use the same data fields.

| Field | Meaning |
| --- | --- |
| `session`, `branch`, `turn`, `revision` | Store ID, active or role branch, turn and starting head. Terminal result and error rows use the head after completion or recovery. |
| `seq`, `request` | Increasing sequence per operation in the TUI and per process for `--events`. Request is the request ID, a tool call ID for tool events or null for host-only work. |
| `event`, `data` | `request` gives scope, snapshot and prompt counts. `text` is a public delta. `tool_start` and `tool_end` give the tool name and available output. `usage` carries normalized metrics. `result` holds the command response. `error` uses the top-level `error` string. |

The UI rejects stale session, branch and revision events, skips duplicates and reloads history after a sequence gap. F4 separates `role-<workflow>_P`, `_A`, `_B` and `_C` events. A role label does not imply an occupied slot. The role view retains at most 16 KiB of public output per role. Missing activity, memory and timings remain unknown.

[Control plans](../crates/agent/src/control.rs) bind session, branch, head, settings revision, before and after values and worker capacity. A session cap cannot exceed the worker limit. The host checks a proposed change again before commit. Model tools can propose a change for host review. They cannot approve it. A successful response identifies the options for the next request. It cannot certify future generation or memory release.

**Optional readback proposal.** Only a worker advertising `meta.engine.amd_preview=true` receives `amd_preview=true` with a template probe. The client then requires an `amd_preview` object containing `effort`, `output` and `capacity`, plus `thinking` and `temperature` when requested. A missing or mismatched response fails before settings change. This branch ships no server implementation. Other workers receive an ordinary template request. The client reports only template acceptance with null readback.

## Measurement and replay

F7 displays the latest observed completion. The trend holds the last 24 observed decode rates relative to their peak. Decode requires matching predicted and completion counts and positive prediction time. Prefill uses new prompt tokens over prompt time. Rounds use prediction time. End-to-end uses the request duration. First text measures arrival of visible text. Prefix reuse and speculative acceptance require both counts and a positive denominator. Worker capacities are separate from live usage.

[ReplayBackend](../crates/agent/src/replay.rs) is selected explicitly with `--replay FILE`. It accepts a legacy JSON array of complete replies or [a schema 1 recording](../tools/cli/recording.json). Each exchange has optional `expect_user` and ordered `frames` with nondecreasing `at_ms` from request start and a JSON `data` object or `"[DONE]"`. Frames go through the same wire decoder without sleeping. Fixture timestamps determine metrics. A wrong prompt, malformed or incomplete stream, or exhausted script fails. There is no live fallback. Session IDs, revision IDs and other host metadata are outside the deterministic reply data.

Replay uses serialized bytes for prompt sizing and advertises one test slot. These are fixture values. Use only disposable workspaces and trusted recordings because tool calls still pass through the real host policy.
