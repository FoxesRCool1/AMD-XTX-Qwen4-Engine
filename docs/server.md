# Server guide

[Quick start](../README.md#quick-start) · [Options](#server-options) · [Cache sizing](#sizing-the-multi-agent-cache) · [Qwen Code](#qwen-code)

**Keep the service on `127.0.0.1` for trusted local clients.** It has no authentication and
shares prompt and image caches within the process. `"cache_prompt": false` bypasses reuse for
that request. It does not erase earlier conversations. Use separate processes for separate
trust domains.

## API

See [Chat Completions and Messages](api-compatibility.md) for supported
content, tool errors, stop reasons, request IDs, `crimson_options` and
[captured responses](api-compatibility.md#captured-examples).
The [compatibility suite](../tools/api_compat/README.md) lists pinned clients
and the checks to run before release.

The model reasons before it answers: the reasoning comes in `reasoning_content` and counts against
`max_tokens`, so a small limit can end the reply before any `content` (`finish_reason: "length"`).
`"chat_template_kwargs": {"enable_thinking": false}` in the request skips the reasoning, and
`"reasoning_effort"` sets the level. The server accepts `low`, `medium`, `high` and
`xhigh`. It maps `medium` to the template's `high` level for top-level requests,
`chat_template_kwargs.reasoning_effort` and `reasoning.effort`.

Chat completions report `usage.completion_tokens_details.reasoning_tokens` as part of
`usage.completion_tokens`. For streams, set `stream_options.include_usage` to `true`.
The count includes newly generated reasoning up to the closing tag, an enabled tool call,
or the generation limit. It excludes delimiters, the forced budget close and any reasoning
already in the prompt. With thinking off or no known closing token, the count is zero.

### Native Qwen4 tokenization

The Harness engine adapter enables this mode when `GET /v1/models` reports
`meta.engine.capabilities.native_qwen4: true`. Other clients keep the existing
GGUF template by default. To opt in, send the same option when counting and generating.

```json
{
  "chat_template_kwargs": {"native_qwen4": true},
  "messages": [{"role": "user", "content": [
    {"type": "text", "text": "hel"},
    {"type": "text", "text": "lo <think>"}
  ]}]
}
```

In this mode each text part starts a new BPE segment. Literal markers in message
text, reasoning, tool schemas, call arguments and results remain ordinary text.
Complete function schemas keep the supplied key order. Fully resolved runs of
tool results follow call order, including their images.

* Send the chat body to `POST /tokenize` to get `tokens`, including expanded image
  cells. This does not start generation or replace the accepted prompt cache.
* The Messages API accepts the same option on `/v1/messages` and
  `/v1/messages/count_tokens`. Its converter preserves separate text blocks
  in this mode, including those inside tool results.
* `POST /apply-template` returns the display string `prompt` and ordered `segments`.
  Each pair `[end_byte, allow_special]` marks the exclusive UTF-8 byte end of a
  segment and its permission to recognize controls. For text-only input, send
  the string as `content` together with `segments` to `POST /tokenize` for the
  same IDs. Ends must increase on character boundaries and cover all bytes.
  Sending just `content` retains whole-string tokenization with `parse_special`.

### Chat options and endpoints

With `tool_choice: "required"` or a named function, the server starts the call immediately,
even when the request enables thinking. Use `"auto"` for reasoning before a possible call.
An unknown function, a forced call without tools or a forced call combined with
`continue_final_message` returns HTTP 400. Once a tool call starts, its arguments are
outside the thinking budget.

Chat `response_format` with `json_object` or non-strict `json_schema` is best-effort
extraction. It strips an opening Markdown fence and can remove text after an
initial object or array. A stream uses bracket tracking. Either transport can
return invalid JSON, a truncated value, an array, leading prose or a value with
the wrong types. Parse and validate the result before using it. Strict response
schemas, Messages structured output formats and strict tool definitions return
HTTP 400 before inference. The sampler does not enforce a grammar.

Endpoints: `/v1/chat/completions` (streaming and tool calls), `/v1/models`, `/tokenize`,
`/apply-template`, `/metrics`, `/slots`, and Anthropic's `/v1/messages` (with `count_tokens`), which
Claude Code speaks. `thinking_budget_tokens` caps the reasoning, as in llama-server. `--reasoning-budget N` gives a
request without one a budget of N tokens, at most three quarters of its `max_tokens`, and `--no-tools-note`
tells a request that has neither tools nor a system message that it has none.

### Prompt progress

Send `"stream": true` and `"return_progress": true` to `POST /v1/chat/completions`
to receive progress before the first generated token. Each update is a normal
chat chunk with an empty delta and a top-level `prompt_progress` object.

```json
{"choices":[{"index":0,"delta":{},"finish_reason":null}],"prompt_progress":{"total":42000,"cache":30000,"processed":34000,"time_ms":8500}}
```

`total` counts the entire rendered prompt. `processed` includes the `cache` tokens
reused from the prefix, so the percentage is `100 * processed / total`.
`time_ms` measures elapsed prompt processing time, excluding queue and model
load time. The final update reaches `total` before any generated text.

### Execution slots

`GET /slots` returns one object per configured execution slot, in order from
`id` 0 through `capacity - 1`. The array keeps its length when the model is
loading or unloaded. Check `GET /health` for readiness. Read these server-wide
counts **once** from any entry in a response.

| Field | Meaning |
| --- | --- |
| `capacity` | Configured number of resident sequences (`--seqs`). |
| `active` | Slots assigned to requests, including prefill and decode. |
| `queued` | Accepted generations waiting for a slot. All requests can be waiting during load. |
| `pending` | `active + queued`, also reported by `/health`. |
| `decode_width` | Number of slots selected for the current decode step, from zero to two. Read once per response. |

For example, with five accepted requests and two occupied slots, **both**
entries report `capacity=2`, `active=2`, `queued=3` and `pending=5`.
With five occupied slots and two waiting jobs, all five entries report
`capacity=5`, `active=5`, `queued=2` and `pending=7`. A slot stays active
between turns. Its `is_decoding` flag is true only during a selected decode
step. Polling can miss a step. Use `timings.pair_rounds` to count shared
rounds after the request finishes.

Finished requests, parked conversations, status queries and rejected requests
do not count. A disconnect releases its place when the worker handles it.

Each slot reports its own `is_processing`, context size `n_ctx`, request
`id_task`, prompt counts (`n_prompt_tokens`, `n_prompt_tokens_processed`
and `n_prompt_tokens_cache`) and committed output count
`next_token[0].n_decoded`. Processed tokens include the reused prefix.
These values need no streaming flags. Free slots have zero request IDs and
token counts. Track `id_task` when polling because a later request can reuse
the same slot. A slot identifies an execution place, independent of client identity.

### Streaming Messages usage

In a streamed `POST /v1/messages` response, `message_start.message.usage`
gives a provisional count of the full rendered prompt. The worker reports
actual prefix reuse in the final `message_delta.usage` before `message_stop`.

| Event for a 10,000-token prompt | `input_tokens` | `cache_read_input_tokens` |
| --- | ---: | ---: |
| `message_start` | 10,000 | 0 |
| Final `message_delta` after reusing 8,000 tokens | 2,000 | 8,000 |

Replace the initial counts with the final values for that stream. Never add
the two events. The final fields count newly processed input, reused input
and generated output (`output_tokens`), respectively matching `prompt_n`,
`cache_n` and `predicted_n` in the worker timings. Treat usage as incomplete
if a stream ends with an error, disconnects or lacks final counts.

### Server lifecycle

`POST /unload` waits for earlier jobs to finish and releases the model from GPU
memory. It returns `{"ok":true}` once the worker has unloaded the model or confirmed
it was already unloaded. The server stays up. The next chat reloads the model,
so a successful response does not reserve the card for another application.
Driver memory counters can lag behind the worker. Check available VRAM before
starting another workload. If the worker is unavailable, the request returns HTTP 503.

After a session, cancellation or retryable load failure the worker checks all tracked heaps and drops the
Vulkan device. With a Linux VRAM counter it waits up to two seconds for
usage to return within 256 MiB of the pre-load value. Another workload can
delay or prevent confirmation. Failure to confirm returns 503. On Linux
the worker also discards resident GGUF pages when it has unique access.
The server retains read-only mappings for reload. OS page cache is separate.

POST /sleep closes inference admission and queues release behind previously
admitted jobs. Both chat APIs return 503 with engine_asleep and instructions
to POST /resume. GET /health reports asleep while this gate is closed.
Health and metadata remain available. Resume reopens admission without
loading. An overlapping resume can reopen the gate before release finishes.
Sleep shares the unload slot. Its default wait is 60 seconds. A positive
--unload-timeout sets both waits. HTTP 504 or client disconnect during sleep
keeps the release queued and the gate closed until resume. Set a finite
timeout for ordinary unload when jobs may run long.

On SIGINT or SIGTERM the Linux server drops connections, cancels requests
and joins its engine worker. A stopped process releases mappings and the
listener. SIGHUP and a hard kill have no graceful teardown, the driver frees the card. Checkpoint publication and
restart are covered separately in the [resource report](resource-integrity-report.md).

`GET /health` includes `loaded` and `pending`. The latter counts queued and
running generation requests. A server that is preloading can report both
`loaded: false` and `pending: 0` until the model is ready.
Lazy loading, idle unload and a temporary shortage of VRAM leave health at HTTP 200.
After a refused load for insufficient memory, the response includes `load_refused: true`
until a successful load. This reports the last attempt. Memory may already be available
again. `crimson agent doctor` reports the last probe under `engine.availability`.
Even `loaded` leaves inference untested. Only a completed request establishes that
the worker could serve that request.

On a device memory refusal the local agent lists up to five large AMD allocations
(at least 256 MiB each) visible under the same Linux user. Each line gives the
executable, PID, MiB and PCI device. Shared allocations may overlap. The agent
suggests `POST /unload` for an idle standalone server or `/sleep` inside a private
native chat. Verify the process and endpoint before acting. No process is stopped
automatically. These local details stay out of HTTP responses and session records.

After a fatal engine error or worker exit, both `/health` and `/` return HTTP 503
with `"status":"stopped"`. Check the logs before restarting. The server checks
the Vulkan loader and device selection before listening. `--print-config` skips this check.

The default is one generation at a time. Experimental `--seqs 2` lets two cached text
requests run together. Image requests and requests with `"cache_prompt": false` run
alone. See [sizing the multi-agent cache](#sizing-the-multi-agent-cache) before
enabling the second slot. For more text clients, see
[rotating resident sequences](#rotating-resident-sequences).

The server admits eight concurrent POST requests including queued jobs
and open chat streams. Unload has one separate slot. A full queue returns HTTP 503
with `Retry-After: 1`. If the unload client disconnects or times out while queued,
the worker skips the abandoned command. Teardown already in progress finishes. Each turn allows up to
16,384 image embeddings. Messages between assistant replies share that limit.
Images from earlier turns still count toward the context and the request body limit of 64 MiB.

### Optional components

Omit `--mmproj` to keep vision off. With `--spec 0` the server skips
the MTP revision digest, upload of block 40, draft tensor addresses,
MTP prefill and drafting. Shared tensor metadata, kernels and the common
cache layout remain. An explicit `--hash-weights` reads the entire file.
The server itself starts no agent and saves no native prompt checkpoint.

Leave `AMD_DECISION` unset or disabled for the ordinary path. With
`auto` a decision build attempts local advice only when the bundle and
weight hashes validate. Otherwise deterministic defaults apply and
`decision_fallback` indicates why. Enforce mode refuses an unavailable
controller. Shadow and advise retain advisory semantics.

Diagnostic records have a generated request ID, API route, reason, prompt,
reused and generated token counts, reasoning budget, queue time, compaction,
agent count, outcome and fallback. Unknown fields are null. The server
cannot infer agent count or client compaction from arbitrary HTTP requests.
The records omit prompts and model output. Ordinary startup logs still show
local paths. Keep stderr private. Round logs use a separate regular file. `--round-log`
adds about 250 bytes per decoding round, holds no text and is never shortened or deleted by the server.
A log that cannot be written, as on a full disk, loses lines and does not stop the server.
GGUF targets, including renamed weights, are rejected.

## Automatic defaults

After [selecting a model](setup.md#model-selection), the server applies the measured
profile for its verified GGUF layout. Both Qwen4-35B-A3B `UD-IQ4_XS` revisions use
131,072 tokens, Q8 K/V, F16 prefill and a 40,960-token shortlist.
An eligible RX 7900 XTX solo text load automatically uses twelve-column verification,
up to three MTP drafts, a draft bridge and longer source matches. The fallback uses
four columns and two drafts. Explicit speculation flags or environment settings retain
manual control. See [solo decoding and file edits](solo-edits.md) for the selection rules,
the pre-load report and the effective settings after load.
Vision stays opt-in with `--mmproj`.

Each flag overrides one setting. For example, `--ctx 65536` selects F16 K/V and F16
prefill automatically. Adding `--kv q8` keeps F16 prefill.
An explicit `--prefill` takes priority over both the environment and automatic selection.

```sh
target/release/crimson server --print-config
target/release/crimson server --ctx 65536 --kv q8 --temp 0 --print-config
```

`--print-config` emits JSON and exits before opening a GPU or a listening socket.
The `sources` object records how context, KV, draft policy, prefill, sampling,
cache limits and idle timeout were selected. For instance, `--prefill` overrides
`PF_F16`, and `PF_MAX_TOK` can set the chunk. Window prefill takes precedence
over both. Supply exactly two finite margins for `--spec 2` or three for `--spec 3`.
Explicit `--call-margins` needs three finite values, active drafting and automatic suffixes.
Conflicting on/off switches and duplicate flags are errors.
The automatic prefill chunk size stays null until the server can check available VRAM.
A running server reports its profile and settings under `meta.engine` in `GET /v1/models`.
After load, `prefill_batch_tokens` gives the effective upper limit for routed experts.
The `xtx_prefill` field identifies the V7 path in the placement plan and on the loaded server.
A batch width equal to `prefill_chunk_tokens` means one chunk per call. See the [batch checks](../bench/PROTOCOL.md#expert-batches).

For thinking mode, valid GGUF `general.sampling.temp`, `top_p` and `top_k` hints override
the model card defaults. Plain answers and forced tool calls keep their own presets.
Sampling flags apply to all modes. A request can still override individual sampling fields.

## Server options

`crimson server --help` lists every option; an option it does not know is refused. The ones
most often needed:

| Flag | Meaning |
| --- | --- |
| `--offline` | Require a numeric loopback listener. Inference works as usual. See [offline scope](setup.md#offline-operation-and-storage). |
| `--diagnostics` | Write a schema 1 JSON record to stderr on generation completion, including failure or disconnect. |
| `--model FILE\|DIR` | select the first shard directly or search a particular directory |
| `--ngram FILE` | Override the [host n-gram table](setup.md#choosing-the-host-n-gram-table). Takes priority over `AMD_ENGINE_NGRAM`. |
| `--hash-weights` | Read the effective weights at startup to report SHA-256 values for benchmarks. Off by default. |
| `--print-config` | preview the selected model and settings without loading the GPU |
| `--ctx 65536 \| 98304 \| 131072 \| 262144` | context size (default 131072). `16384` and `32768` also leave more VRAM to the desktop. |
| `--experimental-context` | Allow 393,216, 524,288, 786,432 or 1,048,576 positions with Q8, one sequence and a successful memory check. See [capacity and retrieval](context-compression-report.md) and the [guarded XTX launcher](xtx-context-checks.md). |
| `--confirm-context N` | Required to serve 786,432 or 1,048,576 positions in this experimental build. Supply the exact `--ctx` value without separators. Planning with `--print-plan` needs no confirmation. |
| `--kv q8 \| f16` | Defaults to F16 through 65,536 tokens and Q8 above that, before dividing the context between sequences. Pin the same format for comparisons. |
| `--kv-hot N` | With a tiered context of 262,144 or more or with `--experimental-seqs`, set the GPU ring positions **per sequence**. Accepts multiples of 1,024 from 4,096 to context minus 1,024. Omit for automatic placement. |
| `--seqs N` | Number of resident conversations (default 1). With 2, both keep the full 262144 context. Smaller contexts are split in half. Values 3 through 5 require `--experimental-seqs`. |
| `--experimental-seqs` | Rotate three to five cached text requests on the RX 7900 XTX. Requires `--kv q8` and `--ctx 32768` or `--ctx 65536` **per sequence**. |
| `--host ADDR`, `--port N` | where to listen (127.0.0.1, 8090) |
| `--device INDEX\|NAME`, `--list-devices` | which card to open, if the default (the RDNA3 card with the most VRAM) is not the right one |
| `--host-expert-layers N` | experimental host placement for routed expert weights, 0 to 40 (default 0) |
| `--auto-host-experts` | [Experimental placement](rdna3-placement.md) keeps the first successful layer count across reloads. Uncapped RX 7900 XTX stays at zero. Conflicts with an explicit count. |
| `--spill-order IDS` | Optional comma-separated permutation of 0 through 39. The selected layers are the first N entries. |
| `--vram-cap-mib MIB` | Test ceiling per local physical heap. Overrides `AMD_ENGINE_VRAM_CAP_MIB` (1–262144 MiB). Does not limit other applications. |
| `--print-plan` | Print admission JSON and exit before upload. Uses Vulkan unless a heap snapshot is provided. |
| `--heap-snapshot FILE` | Inject raw heap data offline with `--print-plan` only. |
| `--spec 0…3` | Pin MTP depth. Omit for automatic selection. Use 2 for the previous default or 0 to disable speculation. |
| `--shortlist N` | Static draft tokens, including control tokens (default 40,960). Use 0 for the full vocabulary or at least 4,096. The server rounds available unique IDs down to whole groups of 4,096 and reports the effective count in `/v1/models` under `meta.engine.shortlist`. The 8,192 recent-token slots are separate. With `--spec 0` the count is zero. |
| `--preload` | load the model into VRAM at start instead of with the first chat request |
| `--park N` | keep up to N conversations in host memory alongside the resident conversations (0–64, default 3). Set to 0 to disable parking. |
| `--park-budget GIB` | shared budget for parked token IDs, checkpoints and packed caches (1–1024 GiB, default 4). Tiered host planes are separate. |
| `--host-cache-budget GIB` | optional limit on host KV and checkpoint buffers (1–1024 GiB), including resident and parked planes, packed caches, spares and temporary overlap. The Vulkan heap reserve still applies. |
| `--idle-unload SECONDS` | free the card after this long without a request. Zero disables idle unload. |
| `--unload-timeout SECONDS` | Return HTTP 504 after this wait. Zero or omitted waits indefinitely. |
| `--reasoning-budget N` | Default thinking limit. Zero ends thinking immediately and -1 disables the default. |
| `--alias NAME` | the model name in responses (default `amd-engine`), for clients that expect a particular one |
| `--temp`, `--top-p`, `--top-k`, `--presence-penalty` | override the profile for requests that leave the field out |
| `--prefill f16\|dense\|split` | If unset, use `PF_F16` when provided, otherwise `f16` with either cache format. |
| `PF_MAX_TOK` (environment) | override the automatic prefill chunk size with a multiple of 64 from 64 to 2,048 in the standard build |
| `PF_XTX_PREFILL` (environment) | V7 defaults to on for the RX 7900 XTX with 2,048-token F16 chunks and an admitted 8,192-token batch. `0` disables the kernels and restores the one-chunk default. An explicit batch setting takes precedence over that default. `1` still respects device, format, ring, tuning and memory checks. |
| `PF_BATCH_TOK` (environment) | Compatible RX 7900 XTX loads default to `auto` with 2,048-token F16 chunks. The planner tries 8,192, then 4,096 and finally one chunk. `0` keeps one chunk. `4096` and `8192` set explicit limits. Cancellation takes effect at the next batch boundary. |
| `--mmproj FILE` | Enables `image_url` parts with base64 data URIs. The server keeps as many projector weights as fit on the card while leaving `--vision-reserve` MiB (default 256) free. It streams the rest from host memory. |
| `--image-min-tokens N`, `--image-max-tokens N` | Per-image resize targets from 8 to 4,096. Both default to 1,024. The default llama.cpp rounding can cross either target. |
| `--image-strict-max` | Enforce the upper target on each image. Off by default. See [image token counts](#image-token-counts). |

### Image token counts

The projector uses one token per 32 × 32 pixels of the resized image. With the
default targets, a 1360 × 768 image rounds up to 43 × 25 cells (1,075 tokens).
A 1361 × 768 image rounds down to 42 × 24 cells (1,008 tokens).

Use `--image-strict-max` for a hard limit. Both examples then use 1,008 tokens.
Only images above the upper target are resized differently. The server fits
the original aspect ratio to the token budget and rounds each side down to
whole cells. This can go below the lower target and change the model's answer.
If the shorter side would have zero cells, the server returns HTTP 400.

To check a request before generation, send its messages to `POST /apply-template`.
For requests with images, `image_tokens` gives the total number of image cells.
Chat completions report the same count in `usage.prompt_tokens_details.image_tokens`.
For streams, set `stream_options.include_usage` to `true`. This count includes
cached images and already contributes to `usage.prompt_tokens`. It excludes the
surrounding vision tags and any `<|image_pad|>` written as text.

In `GET /v1/models`, `meta.engine.image_tokens` lists the minimum target,
maximum target and tower capacity. `meta.engine.image_strict_max` shows whether
the upper target is enforced. The tower capacity and the per-turn limit of
16,384 image cells apply in both modes.

### Comparing context sizes

The startup log shows the configured context, the effective KV format, and the
context and GPU capacity of each sequence. `/v1/models` reports the same under
`meta.engine.ctx` (the `--ctx` value) and `meta.engine.seq_ctx` (one sequence's
context). For example, use `--kv q8 --seqs 1` with both `--ctx 98304` and
`--ctx 131072` for the same prompt. Keep the prefill chunk size and cache reuse
fixed as well.

At `--ctx 262144 --kv q8` one sequence gets a 106,496-token GPU ring by
default. Two sequences get 41,984 each. With spare VRAM, adding
`--seqs 2 --kv-hot 65536` increases each ring to 65,536 positions at a
combined cost of about 538 MiB extra VRAM. Host history still covers the
full context. Larger rings also move the length at which parking hands
over the host planes. The server can fail to load if the extra buffers
exceed the GPU budget. Do not combine `--kv-hot` with the test variable
`KV_HOT`.

### Prefill chunk size

On the RX 7900 XTX the server selects **2,048 tokens** for F16 prefill when the
remaining VRAM budget allows it. After loading the decoder and draft shortlist,
it checks the device and BAR heaps and keeps the configured device reserve.

`AMD_ENGINE_DEVICE_KEEP_MIB` sets the allocator headroom in MiB for this server
(default 256, range 64–262144). A smaller margin increases the risk of eviction
or a GPU hang when other applications allocate memory. Keep the default on a
shared desktop. The separate `--vision-reserve` can require more headroom.
`--print-config` reports `device_keep_bytes` and any `vram_cap_bytes`.
It uses **1,024** when space is tight, on other cards or with split or dense prefill.
An explicit `PF_MAX_TOK` takes precedence. The allocation checks still apply.

The server reassesses the budget on each load, including after an idle unload.
While unloaded, `/v1/models` reports
`prefill_chunk_tokens` and `prefill_scratch_bytes` as `null` for automatic selection.
After loading, check both fields under `data[0].meta.engine`. To reproduce the
older 1,024-token runs, use `PF_MAX_TOK=1024 target/release/crimson server`.

### Rotating resident sequences

On a Radeon RX 7900 XTX, first check whether three independent text
conversations fit. Use the same model and device for both commands.

```sh
target/release/crimson server --device '7900 XTX' --experimental-seqs --seqs 3 \
    --ctx 32768 --kv q8 --kv-hot 16384 --print-plan
```

Read `fits`, `short_bytes`, `need` and the available budgets in `snapshot`.
Only start a fitting plan. Remove `--print-plan` to serve it on loopback.
The worker checks the available memory again at load and after unload.
Changes in desktop VRAM use can affect the decision.

Each request keeps its sequence until completion or cancellation. A single
ready request decodes alone. The worker takes up to two ready requests in
FIFO order for one verify window and returns unfinished requests to the
back of the queue. With five continuously ready requests the order can be
AB, CD, EA, BC, DE. A pending prefill gets one bounded step after at most
four decode selections, or sooner if no request can decode. A turn change
keeps the active histories in their own slots. A later request can reuse a
free slot's prefix. Parking applies when replacing inactive histories.

| `--seqs` | Example `--kv-hot` | Total positions at 32K per slot | Total positions at 64K per slot |
| --- | --- | --- | --- |
| 3 | 16384 | 98,304 | 196,608 |
| 4 | 12288 | 131,072 | 262,144 |
| 5 | 10240 | 163,840 | 327,680 |

The examples are starting points for planning. Omit `--kv-hot` to request
full device KV, which may exceed the available VRAM. A ring keeps recent
positions on the GPU and allocates full Q8 planes in host memory. At five
slots these planes alone take 1,870 MiB for 32K or 3,740 MiB for 64K.
Also allow for checkpoints, parking, weights and scratch space. Use the
flag for rotation and leave the `KV_HOT` environment override unset.

Check `seqs`, `seq_ctx`, `total_ctx`, `kv_hot`, `max_decode_width` and
`experimental_seqs` in `--print-config` or `/v1/models` under
`data[0].meta.engine`. A request must fit its prompt and requested output
in `seq_ctx`. An excessive output limit returns HTTP 400. The server still
admits up to eight HTTP requests, including waiting jobs and open streams.

Keep prompt caching enabled. Image inputs, private uncached requests,
host expert offload, swarm routing, side jobs and explicit native checkpoint
controls are unsupported here. Use the existing one- or two-slot modes for
their respective workloads. For synthetic isolation and admission checks,
see [the rotation tests](../tools/multiagent/README.md#resident-rotation).

### Sizing the multi-agent cache

Each request has its own token allowance. A child can fill its context even if the
parent is near its limit. The parent still needs room for the child's result when
you send that result back. At the limit the server returns HTTP 400. With one
position left it allows one output token.

When space runs out, the server weighs the tokens a replay would cost against
how recently it used each conversation. A long main conversation can outlast short
branches. On a full shelf the server skips parking an old prompt when it detects
a history edit that retained recent text. This is a heuristic because the API has
no conversation identifier. A complete replacement may look like a new conversation.
Short histories on the tiered cache reserve space in groups of 1,024 tokens so
the next turn can reuse the previous allocation. Both budgets include this padding.

If `cache_events` shows evictions with `reason: "shelf_budget"` and you have
RAM to spare, try `--park-budget 16`. Raise `--park` for `"shelf_count"` evictions.
[Matthew Lenz (@matthewlenz)](https://github.com/matthewlenz) contributed both
options in [PR #9](https://github.com/Maggus407/AMD-Engine/pull/9).
In his single-card test with three sub-agents, raising the budget from 4 to
16 GiB reduced full rereads of the main 95K-token prompt from three to zero.

With one resident slot, two conversations longer than the on-card KV ring can
trade places directly. Only one such conversation fits on the shelf at once.
An unrelated third request can evict the parked parent even with unused shelf
space. Its next turn then has to read the prompt again. Look for an `evict`
event with `reason: "handover"`. Increasing `--park` alone cannot prevent it.
For two long conversations and occasional side requests, see the
[one-slot and two-slot tests](../tools/multiagent/README.md).

At `--ctx 262144 --kv q8 --seqs 2` the resident KV planes alone require 5,984 MiB
of RAM. A parked long conversation or a spare set of planes adds another 2,992 MiB.
Allow room for checkpoints and copies on top of that. The server rejects a host cache
limit below the resident minimum before loading the model. During a request it can
release unused buffers, skip a checkpoint or decline to park a conversation. A
refused park leaves the other parked conversations intact. Later requests may
have to read more prompt tokens again.

The two budgets overlap. `--park-budget` counts the contents of the shelf, including
the parked token IDs. `--host-cache-budget` counts the requested sizes of Vulkan host
cache buffers. Leave additional RAM for model pages, the n-gram table, token IDs,
allocation overhead and other processes.

Check `/v1/models` under `data[0].meta.engine` for `park`, `park_budget_bytes`,
`resident_host_kv_bytes` and `host_cache_budget_bytes` (null when omitted).
Chat responses include the following fields under `timings`, also in the last
streamed chunk.

- `cache_events` lists parking attempts, evictions and restores in order. A park
  reports its reason, sequence length, unthinned charge, previous shelf bytes,
  handover mode and whether it changed older entries. An eviction identifies the
  victim length. A restore with `branch: true` and `retained: false` consumed the
  original entry even if `evicted_n` is zero.
- `cache_memory` is a snapshot for the whole decoder. `total_bytes` includes the
  resident, spare and parked planes, active and free checkpoints and packed
  payloads with parked checkpoints. `shelf_bytes` counts the parked payloads and
  token IDs. `peak_bytes`, `reclaimed_bytes` and host cache cap `refusals` cover
  the time since the model loaded. `park_refused` applies to this request.
- `pair_rounds` counts actual shared decode rounds for this request. A shared
  round appears on both requests. `prefill_wait_ms` measures time spent
  waiting in decode while the other request runs a prefill turn.

The opt-in coding harness sends `swarm_pair` only for concurrent A and B
requests. The tag contains a matching 64-digit hexadecimal `group` and
distinct `role` values A and B. When at most 2,048 prompt tokens remain,
the worker can schedule the sibling prefill before the usual 256-token
decode threshold. An explicit `DUO_LONG` overrides this policy. The
`sibling_rounds` timing counts shared windows with that matching peer.
The tag grants no cache access and requires no `AMD_SWARM` setting.

The [SWARM experiment](../tools/multiagent/README.md#swarm-experiment) adds
optional scheduling hints for cacheable text on a dedicated loopback server.
Leave `AMD_SWARM` unset for normal service. The cache is process-wide. Only
run the experiment with one trusted local user.

When a client disconnects, the worker releases its share of the admission
permit when it handles the cancellation.
`/metrics` reports queued or running jobs in `amd_engine_requests_pending`.
`amd_engine_requests_disconnected_total` counts jobs whose client was gone when
the worker finished successfully. Engine failures are counted separately.

## Qwen Code

[Example provider configuration](../tools/qwen-code/settings.json) for the `qwen` CLI.
The example uses a router on port 8080. For a direct connection change the base URL
to `http://127.0.0.1:8090/v1`.
