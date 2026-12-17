# Tool routing contract

How the agent decides which tools a request shows, and what has to be true before one runs. Everything is off by
default. [Model-specific checks and cost comparison](harness/h00-5/step24.md) · [Results](tool-routing-report.md) · [Tasks and bars](../todo/2026-12-15-tool-routing.md)

## Use

```sh
crimson agent chat --workspace "$PROJECT" --direct-intents \
    --tool-routing bm25 --tool-cache mixed --tool-catalog configs/tool-routing/catalog.json
```

| Option | Meaning |
| --- | --- |
| `--tool-routing MODE` | `off` (default), `core`, `all`, `rules`, `bm25`, `blink`, `hybrid`, `adaptive`. The last three run in shadow with BM25 active until evaluated for the main model. `shadow` leaves today's tools in place and records what a candidate would have shown. `shadow:bm25` does the same next to an active mode. |
| `--tool-cache` | `k1` chooses at every step, `k2` (default) once per task, `k3` never changes the tool block and uses handles, `mixed` starts like `k2` and uses handles from 8,192 prompt tokens on. `--tool-routing all` is K0. |
| `--tool-k 5 --tool-budget 2048` | Tools and schema tokens beyond the core. A needed tool that does not fit is reported as `conflict`, never shortened. |
| `--tool-catalog FILE` | A reviewed local catalog with canned results, for development. It starts nothing and opens no connection. |
| `--tool-assets DIR`, `--tool-bundle DIR` | Installed Blink files (default `AMD_DECISION_ASSETS`, needs the `blink` feature) and a trained head. Nothing is downloaded. |
| `--direct-intents` | Status, context, settings and one-task swarm requests without a model call. |
| `agent catalog list\|explain ID\|search TEXT\|diagnose TEXT` | Tools, contract, cost, and why one was chosen. No model and no session needed. |
| `agent catalog revoke ID\|allow ID` | Withdraw a tool or a whole source from a running session. It applies to the next call, not the next request. |

MCP servers work as on the CLI branch: `/mcp`, `/mcp inspect|start|list|load|allow|deny|stop` in chat with
`--trust-project`. Connecting a server registers its tools. It does not permit a call.

## Who owns what

| Part | Owner | Boundary |
| --- | --- | --- |
| Entries, snapshot, schema check, ranking, handles | `crates/routing` | No I/O beyond files it is given. Never grants a right. |
| Which tools a request shows, last check, events | `crates/agent/src/route.rs`, `route/` | One router per process. Roles and the task pipe never use it. |
| Rights, snapshots, checks, evidence | `tools.rs`, `session/` | Unchanged. Routing asks, the agent decides. |
| MCP transport and approvals | `mcp.rs`, `mcp/` | Copied from `feat/harness-cli-tui` at 84061ad. One line and `mcp/catalog.rs` added. |
| Skills, settings | `skills.rs`, `control.rs` | Copied unchanged. A skill is text, not permission. |
| Encoder | `crates/decision` | One table per process, shared with the controller. |

## States of a tool

| State | Decided by |
| --- | --- |
| Registered | `Registry::replace`, one source at a time, completely or not at all |
| Allowed | `Access::check`: role, source, offline, required capability, and the withdrawal list |
| Findable | Allowed and not `manual`. Filtered **before** ranking, so a forbidden tool cannot shift a rank |
| Visible | In the tool block of this request, or behind a handle from `tool_search` |
| Executable | `Router::admit`, right before the call |

`admit` checks, in this order: the name was declared in this request, the contract hash is the one that was sent, the
right still exists, the arguments match the schema, and for a handle the same for the tool behind it.

## Failures

| Case | Result |
| --- | --- |
| Undeclared name, arguments that are not an object | The turn ends as before (`--close-turns` turns it into feedback) |
| Wrong type, range, missing or unknown field | Tool result with `error` and `executed: false`. Nothing is converted or guessed |
| Contract changed or right withdrawn | Same, and the tool is gone from the next request |
| Two calls share one provider ID in a response | Reject the whole response before dispatch, including when both arguments match |
| A later request reuses a provider ID | Recheck the new call independently. The [internal ID](harness/h00-5/step22.md) includes the generation and call index |
| MCP timeout or lost acknowledgement during tool execution | Keep the intent pending and stop the turn. Reconcile the outcome before restoring |
| Writer killed during a call | The call stays `pending`. The next turn refuses to start until it is resolved |
| Third search in one step, or the same search again | Refused. The model is told to name the missing capability, with handles also which ones it can call |
| Unknown, expired or missing handle | Refused, with the handles that work now in `usable_handles` |
| `/new` or `/session` inside a chat | Selection, handles, found tools and MCP tools of the old session are dropped |
| Matching tool without permission | Listed under `not_permitted` with the reason |
| Encoder missing, slow or damaged | BM25, with the reason in `fallback` |
| Damaged trained bundle | The observer tries a verified `previous` head, then hybrid with Blink or BM25 without it. The active deterministic selection stays in place. |

Schema keywords the local check does not know are listed by `catalog explain` as `unchecked_keywords`. A tool with unsupported rules fails schema validation before execution. Text from a
server is cut to 240 characters, its examples are ignored, and its claims about its own effects are not used.

## Prompt rules

The tool block is the first thing in the prompt. Changing one character of it makes the engine evaluate everything
after it again. So core tools keep their usual order, all others follow by ID, object keys are sorted, and no score,
revision, time or random ID appears there. A handle's text depends only on contract and policy revision. A handle works
in the turn that issued it and the next one, in the same session and branch.

`k2` and `mixed` choose again after compaction, a model or binary change, or a withdrawn tool, and at a new user
request while the prompt is below 8,192 tokens. A tool the user names exactly is shown at once by `k1` and `k2`. With
handles it is the first hit of a search, because showing it would cost the whole prefix.

For text requests with tools and temperature ≤ 0, the server matches the prefill batches of a cold start.
This applies even when the agent does no selection. A shared token prefix can end inside a batch, include a
previously generated answer, or have different system boundaries. The engine reuses the latest checkpoint
through which all batches match and evaluates the rest again. `prefix_n` still reports shared tokens and
`cache_n` reports the number actually reused. A request with `cache_prompt: false` uses the same header
boundaries without reading the session. Sampling and image requests keep their existing reuse policy.

## Events

Saved in the session like all others. Unknown values are null.

| Kind | Fields |
| --- | --- |
| `tool_route`, before each request | `v, session, branch, turn, step, catalog_rev, policy_rev, variant, mode, cache, used, reason, fallback, conflict, unclear, selected, visible, selected_count, visible_count, tool_schema_tokens, tokens_estimated, router_us, embeddings`. In shadow mode also the model-specific `quality` key and `candidate` with `applied, variant, used, fallback, selected, tokens, unclear, router_us` |
| `tool_search` | `turn, query_terms, expansion, found, used, fallback, schema_tokens, cache, embeddings, router_us` |
| `tool_gate` | `id, name, output` of a call that did not run |

The next `request` and `reply` in the same branch belong to a `tool_route`. `reply.timings` has `prefix_n` (common
prefix with the best held sequence), `cache_n` (really reused), `prompt_n` (evaluated), `prompt_ms`, `rounds`.
Selection, search, call, permission and execution are separate records: a found schema is not a call.

## Native tools with routing on

`task_status`, `request_user_input` (ends the turn, the next message is the answer) and `tool_search` are always
visible. `read_symbol`, `get_test_evidence`, `engine_status`, `engine_models`, `engine_configure` and `engine_restore`
are ranked like any other tool. A setting the model proposes is checked as one change and waits for
`/engine confirm ID`. Existing names (`read_range`, `search`, `run_check`) stay. There is no local shell tool, because
none exists outside the benchmark pipe and adding one would be a new permission.

## Where it meets the chat client

`chat.rs` stays the only dispatcher. It calls `extend.rs` in three places: `prior_settings` before a line, `intent` for
requests the host answers, and `offer_tools` after `/mcp`. `chat_actions.rs` calls `Shared::leave` when the session
changes. `mcp.rs` has one added line for `mcp/catalog.rs`. Event kinds above are new, none was renamed. The session format
did not change.

## Switch off

Leave out `--tool-routing` and `--direct-intents`. Building without `--features blink` removes the encoder.
