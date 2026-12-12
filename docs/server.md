# Server guide

[Quick start](../README.md#quick-start) · [Options](#server-options) · [Cache sizing](#sizing-the-multi-agent-cache) · [Qwen Code](#qwen-code)

**Keep the service on `127.0.0.1` for trusted local clients.** It has no authentication and
shares prompt and image caches within the process. `"cache_prompt": false` bypasses reuse for
that request. It does not erase earlier conversations. Use separate processes for separate
trust domains.

## API

The model reasons before it answers: the reasoning comes in `reasoning_content` and counts against
`max_tokens`, so a small limit can end the reply before any `content` (`finish_reason: "length"`).
`"chat_template_kwargs": {"enable_thinking": false}` in the request skips the reasoning, and
`"reasoning_effort"` (`low`, `high`, `xhigh`), top level or inside `chat_template_kwargs`, sets how
much of it there is.

`"response_format": {"type": "json_object"}` (or `json_schema`) does not constrain the model, but the
answer is cut down to the JSON itself, streamed or not: no code fence, nothing after it.

Endpoints: `/v1/chat/completions` (streaming and tool calls), `/v1/models`, `/tokenize`,
`/apply-template`, `/metrics`, `/slots`, and Anthropic's `/v1/messages` (with `count_tokens`), which
Claude Code speaks. `thinking_budget_tokens` caps the reasoning, as in llama-server. `--reasoning-budget N` gives a
request without one a budget of N tokens, at most three quarters of its `max_tokens`, and `--no-tools-note`
tells a request that has neither tools nor a system message that it has none.

The default is one generation at a time. Experimental `--seqs 2` lets two cached text
requests run together. Image requests and requests with `"cache_prompt": false` run
alone. See [sizing the multi-agent cache](#sizing-the-multi-agent-cache) before
enabling the second slot.

The server admits eight concurrent POST requests across routes, including queued jobs
and open chat streams. When full it returns HTTP 503. Each request may contain at most
16,384 image embeddings in total.

## Server options

`amd-engine-server --help` lists every option; an option it does not know is refused. The ones
most often needed:

| Flag | Meaning |
| --- | --- |
| `--model FILE` | the first shard, if it is not in one of the places the engine looks in |
| `--ctx 65536 \| 131072 \| 262144` | context size (default 131072). `16384` and `32768` start as well and leave more VRAM to the desktop; they have not been measured |
| `--seqs 1 \| 2` | resident conversations (default 1). Experimental two-slot mode can run two text generations together. At 262144 each keeps the full context. Smaller contexts are split in half. |
| `--host ADDR`, `--port N` | where to listen (127.0.0.1, 8090) |
| `--device INDEX\|NAME`, `--list-devices` | which card to open, if the default (the RDNA3 card with the most VRAM) is not the right one |
| `--host-expert-layers N` | experimental host placement for routed expert weights, 0 to 40 (default 0) |
| `--spec 0…3` | speculation depth with the model's own MTP block (default 2) |
| `--preload` | load the model into VRAM at start instead of with the first chat request |
| `--park N` | keep up to N conversations in host memory alongside the resident conversations (0–64, default 3). Set to 0 to disable parking. |
| `--park-budget GIB` | shared budget for parked token IDs, checkpoints and packed caches (1–1024 GiB, default 4). Tiered host planes are separate. |
| `--host-cache-budget GIB` | optional limit on host KV and checkpoint buffers (1–1024 GiB), including resident and parked planes, packed caches, spares and temporary overlap. The Vulkan heap reserve still applies. |
| `--idle-unload SECONDS` | free the card after this long without a request |
| `--alias NAME` | the model name in responses (default `amd-engine`), for clients that expect a particular one |
| `--temp`, `--top-p`, `--top-k`, `--presence-penalty` | sampling defaults for requests that leave the field out (otherwise the model card's values) |
| `PF_MAX_TOK` (environment) | override the automatic prefill chunk size with a multiple of 64 from 64 to 2,048 in the standard build |
| `--mmproj FILE` | image input: `image_url` parts (data: URIs, base64) through the vision tower of FILE, 1024 tokens per image (`--image-min-tokens`, `--image-max-tokens`); its weights go on the card as far as more than `--vision-reserve` MiB (256) of VRAM stay free, the rest is streamed from host memory |

### Prefill chunk size

On the RX 7900 XTX the server selects **2,048 tokens** for F16 prefill when the
remaining VRAM budget allows it. After loading the decoder and draft shortlist,
it checks the device and BAR heaps and keeps the 256 MiB device reserve.
It uses **1,024** when space is tight, on other cards or with split or dense prefill.
An explicit `PF_MAX_TOK` takes precedence. The allocation checks still apply.

The selection lasts for the process lifetime, including idle unloads. Restart the
server to reassess the budget. Before the first load, `/v1/models` reports
`prefill_chunk_tokens` and `prefill_scratch_bytes` as `null` for automatic selection.
After loading, check both fields under `data[0].meta.engine`. To reproduce the
older 1,024-token runs, use `PF_MAX_TOK=1024 target/release/amd-engine-server`.

### Sizing the multi-agent cache

Each request has its own token allowance. A child can fill its context even if the
parent is near its limit. The parent still needs room for the child's result when
you send that result back. At the limit the server returns HTTP 400. With one
position left it allows one output token.

If `cache_events` shows evictions with `reason: "shelf_budget"` and you have
RAM to spare, try `--park-budget 16`. Raise `--park` for `"shelf_count"` evictions.
[Matthew Lenz (@matthewlenz)](https://github.com/matthewlenz) contributed both
options in [PR #9](https://github.com/Maggus407/AMD-XTX-Qwen4-Engine/pull/9).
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

When a client disconnects, the worker releases its share of the admission
permit when it handles the cancellation.
`/metrics` reports queued or running jobs in `amd_engine_requests_pending`.
`amd_engine_requests_disconnected_total` counts jobs whose client was gone when
the worker finished successfully. Engine failures are counted separately.

## Qwen Code

[Example provider configuration](../tools/qwen-code/settings.json) for the `qwen` CLI.
The example uses a router on port 8080. For a direct connection change the base URL
to `http://127.0.0.1:8090/v1`.
