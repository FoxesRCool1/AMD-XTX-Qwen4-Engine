# Changelog

Measurements and the history of every subsystem are in `TODO.md` and `TODO-history.md`; this file lists
what changes for someone who uses the engine.

## 0.2.0 (2026-12-17)

- The project is now Crimson. Use `crimson agent`, `crimson info` and
  `crimson server`. Install the matching `crimson-server` beside `crimson`.
  Existing model IDs, session directories and environment variables still work.

- The experimental coding agent now stores new sessions in format 7.
  Preview an upgrade with `crimson agent migrate` before using `--apply`.
  Older clients require a [pre-upgrade backup](docs/harness/README.md#going-back-to-an-older-client).
- Inspect local model profiles and preview a change with `agent model-switch PORT`.
  Applying the change requires explicit approval. The tested 27B profile supports
  text only. Session history survives the return to the 35B worker.
- Reduced snapshot verification and session storage overhead. Preparing a fresh
  Python interpreter early requires both `AMD_AGENT_PREPARE_PYTHON=1` and
  `--check python`. Performance targets for large projects remain open.
- [Restricted agent defaults](docs/harness/h00-5/release-defaults.md) keep edits,
  checks and live input opt-in. Side replies cannot authorize actions. Live
  follow-ups reject recognized unsupported requests and recheck saved instructions
  on resume. Automatic repair and Git publication remain unavailable.
- `agent doctor` now identifies Git demo builds. Server `--print-config` reports
  listener policy, optional build features and the source of Side, Swarm and
  decision settings. Package builds reject unexpected Cargo features.

- F16 prefill on the RX 7900 XTX runs the routed experts over up to 8,192 prompt tokens at a
  time when memory permits, with the same output bits. `PF_BATCH_TOK` overrides the size and 0
  turns it off. The idea is from [scoria](https://github.com/thiefyzheng/scoria).
- Added `POST /unload`, pending counts and per-sequence context reporting with contributions
  from [Lele7663 in PR #12](https://github.com/Maggus407/AMD-Engine/pull/12).
  Unloads have a separate queue and an optional `--unload-timeout`. A stopped worker
  reports HTTP 503 on `/health`. Busy queues send `Retry-After`.
- Added BF16 n-gram support following [arjeousski's PR #11](https://github.com/Maggus407/AMD-Engine/pull/11).
  Select a replacement with `--ngram` or `AMD_ENGINE_NGRAM`. Inspect the selection
  with `--print-config` and request digests with `--hash-weights`.
- The RX 7900 XTX selects 2,048-token F16 prefill when memory permits, checking
  on every load. Added shared BAR and available RAM checks. Host cache allocation
  failures can decline a park or checkpoint without stopping the worker.
  Eviction takes replay length and recency into account.
- Unrolled matrix products use the single-column pipeline for speculative decoding
  ([issue #13](https://github.com/Maggus407/AMD-Engine/issues/13)). Use `bash tools/check-spec.sh`
  to check parity locally. Startup checks subgroup support and logs driver and compiler
  details. Both binaries include the source commit in `--version`.
- The server recognizes delimiters by token ID, accepts `medium` reasoning effort
  and starts required tool calls immediately. The draft shortlist accepts zero
  or at least 4,096 entries. Duplicate options and missing values produce errors.
- The image limit applies per turn. Added `--image-strict-max` and `image_tokens`
  reporting. Model discovery checks the checkout's `models/` directory even when
  launched elsewhere. Errors identify the failing shard.
- Endpoint benchmarks omit the hostname, command line, URL and absolute input
  paths. The comparison tool understands older host-cache metadata.

- Added experimental `--seqs 2` for two resident conversations and overlapping
  text generation. The default remains one. At `--ctx 262144` each conversation
  keeps the full context. Smaller contexts are split between the two.
- Fixed stale pending-request counts after worker loss and preserved the original
  engine error for queued work held by a preloaded worker. A cancelled prefill
  counts only the prompt tokens actually decoded. Added
  `amd_engine_requests_disconnected_total` and [multi-agent release checks](tools/multiagent/README.md).

- A refused park leaves other conversations and their checkpoints intact. A successful
  park removes only the checkpoints needed after accounting for evictions. System
  headers and recent prompt ends stay with each conversation across resident switches
  and restores.
- Added optional `--host-cache-budget GIB` for host KV and checkpoint buffers.
  `--park-budget` keeps its existing scope. Chat timings now include `cache_memory`
  and ordered `cache_events`, including work before a cold request and both stages
  of a response with a reasoning budget.

- The server stops decoding if a GPU error occurs while parking a conversation, including
  before a request with `cache_prompt: false`. Insufficient parking space still allows
  the request to run and sets `timings.park_refused`. Rust callers of `Session::park_live`
  now receive `gpu::Result<ParkOutcome>` with `Skipped`, `Refused` or `Parked` on success.

- Added `--park` and `--park-budget` to configure how many conversations the server keeps
  in host memory and how much memory they share. Defaults remain 3 conversations and 4 GiB.
  Thanks to [@matthewlenz](https://github.com/matthewlenz) for the implementation and
  multi-agent benchmarks in [PR #9](https://github.com/Maggus407/AMD-Engine/pull/9).

- Added a [resumable kernel tuner](tools/tune/README.md) and a trace reader for cold
  prefill. The experimental `engine/xtx-sparse` feature stays off by default. In
  [XTX tests](research/2026-12-12-xtx-release.md), it improved decode throughput
  but slowed cold prefill. The GPU measurements used a development build that also
  contained separate, unpublished multi-sequence changes.

- Added an opt-in `gpu/blocking-wait` build feature for CPU-limited rentals. The default
  still polls GPU fences. [Testing on a second XTX](bench/PROTOCOL.md#testing-on-a-second-xtx)
  covers the portable test bundle and cloud baseline comparisons.

- `crimson --model FILE quant-check` compares a candidate GGUF against the current
  UD-IQ4_XS layout without a GPU. The loader now checks each tensor's role, shape and shard.
  `tools/compare-xtx.py` compares matched XTX benchmark runs offline.

- Experimental `--host-expert-layers N` moves selected routed experts to system memory for
  smaller RDNA3 cards. The XTX default remains zero. The server checks weight budgets before
  prefetching the lookup table.
- POST requests share eight slots. Excess requests return HTTP 503. Images are limited to
  16,384 embeddings per request. Fractional token limits are rejected.
- Cold requests bypass shared image embeddings. Prefix matching uses the full image ID and
  grid. Usage accounts for the forced end of reasoning.
- Updated `serde_json` to 1.0.157. Model metadata now reports `mmproj` and `round_log` as
  true or null and only the executable filename in `binary`.

- Prefill attention reads the K/V cells of two adjacent prompt positions in one product
  (`pf_pair_union`, `pf_attn_pair`): cold prefill about 7 % faster (4,874 → 5,199–5,244 prompt tok/s on a
  19.5K prompt, 4,676 → 5,024–5,031 on a 128K prompt). Queries, cells and weights enter these products as
  single f16. `PF_ATTN_PAIR=0` restores the previous kernel.
- At `--ctx 262144`, decode past about 104K tokens of context reads the attention index once for all
  columns of a verify window: about 2 % faster at 250K (272 → 277 tok/s), the same output. Shorter
  sequences and smaller contexts are unchanged. `ATTN_SCORE_WIN=0` restores the previous kernel.

- At `--ctx 262144`, prefill past about 130K tokens reads the K/V history it needs from host memory once
  per chunk and layer instead of once per pair of prompt positions: a cold 250K prompt 28–30 % faster
  (3,524–3,566 → 4,526–4,607 tok/s, first token after 54–55 s instead of 70–71 s), the same output.
  `PF_STAGE=0` restores the previous path.
- At `--ctx 262144`, decode between about 104K and 131K tokens of context is 1–2 % faster (a simpler top-k
  that selects the same blocks there), the same output. `TOPK_ONE=0` restores the previous form.
- A conversation keeps state checkpoints at the end of the last two prompts and of the system message: a
  resent or rewritten last turn starts at once (one token to decode instead of 1.7–3.6K, at 245K 42 ms
  instead of 1.2 s to the first token), and edits further back re-read fewer tokens.
- The draft index over the conversation is kept between requests: a resent turn at 250K tokens starts
  after about 10 ms instead of 40.
- The engine stops using the card for good, with an error, at the first page fault or lost device instead
  of submitting more work (which had reset the card once in testing).
- The checkpoint at the end of a conversation's system part is taken only when that part is at least
  1,024 tokens long, and where it really ends (behind the client's system message, not only behind the
  tool list). A chat without tools no longer starts with a chunk of the template's 13-token system block:
  its first request gets the first token about 45 ms sooner (184 → 139 ms for a 466-token prompt). A new
  conversation on the same system prompt and tools re-reads 3 tokens of it instead of up to 3,300 (first
  token after 0.34 s instead of 0.60 s). `CKPT_HEADER_MIN=0` restores the previous rule.
- An append of 26 to 38 new tokens to a conversation goes through a prefill chunk instead of single
  windows: first token after 51–58 ms instead of 62–94 ms. `PF_CHUNK_MIN=40` restores the previous limit.
- `--preload` loads the model into VRAM when the server starts instead of with the first chat request,
  which then does not wait for the load (about 1.6 s). Off by default: the card is taken from the start.
- `timings.prefix_n`: the prompt tokens a request shares with a conversation the engine still holds;
  `prefix_n − cache_n` of them were read again.

- Sessions (an outside audit, five findings):
  - a request that shares only the beginning of a parked conversation (a sub-agent on the same system
    prompt, an edited history) no longer discards the rest of that conversation: going back to it
    decodes nothing again (11.6K tokens: 17 ms instead of about 2.5 s);
  - a request cancelled while an image is being decoded keeps what was decoded, and a new image in the
    next request no longer drops the conversation the decoder holds;
  - an image prompt that ends within a few dozen tokens of the context size no longer stops the engine
    after a prefix hit;
  - when host memory is too short to park a conversation, the conversations already parked stay;
  - a request that is refused (too long, a bad parameter) no longer empties the tokenizer's cache of
    the conversation before it.
- `timings` reports `parked`, `unparked` and `swap_ms`, and where the prompt started and what keeping the
  conversations cost: `resume` (`live`, `checkpoint`, `parked` or `reset`), `ckpt_n` / `ckpt_ms`,
  `flip_n` / `flip_ms` / `tier_ms` (the 262144 cache's ring ↔ host bookkeeping), `pre_ms` (`resume`,
  `shortlist`, `suffix_join`: host time before the prompt's GPU work) and `slot_promotions` (262144 only).
- `tools/agent-replay.py`: an agent session with scripted turns (Qwen Code's request shape, tool results of a
  real session's sizes) against the endpoint, from 8K to 250K tokens; `--dry` checks on the host that each
  request extends the one before.
- `PF_TRACE=1` (server, tests, examples): one line on stderr per prefill chunk, prompt checkpoint and change
  of the 262144 cache's kernel form, with the time split into GPU wait and host parts and stamps that match
  `journalctl -k -o short-monotonic`. Off by default; nothing else changes.
- DFlash2 (the external block drafter, Unsloth's GGUF files of 2026-12-09) was measured again and is not
  used: on this engine's output it confirms 1.1–2.0 of its 7 proposals per round at temperature 1, and no
  way of mixing it with the built-in MTP drafts comes out ahead (`bench/DFLASH2-FINDINGS.md`). The engine
  and the server do not read a drafter file; serving is unchanged. New for whoever wants to repeat the
  measurement: a CPU reference of the drafter with a parity test against llama.cpp
  (`cargo test -p reference --release --test dflash`), `examples/dflash_taps`, `examples/dflash_replay`
  and `tools/dflash-project.py`.
- Server: Anthropic's `/v1/messages` (with `count_tokens`), which Claude Code speaks, `/slots`, and
  `thinking_budget_tokens` to cap the reasoning (public PR #4, @FoxesRCool1).
- Server: `reasoning_effort` is also read inside `chat_template_kwargs` (llama-server's form; it was
  ignored there), and a non-streaming answer to `response_format` `json_object` / `json_schema` is cut
  down to the JSON itself, without a code fence or text after it. `--alias NAME` sets the model name in
  responses; `--temp`, `--top-p`, `--top-k`, `--presence-penalty` set sampling defaults for requests that
  leave the field out (public PR #5, @FoxesRCool1).
- Server: `--reasoning-budget N` gives a request without `thinking_budget_tokens` a thinking budget of N
  tokens, at most three quarters of its `max_tokens`; `--no-tools-note` adds a system message that says
  there are no tools to a request with neither tools nor a system message. Both off by default (public
  PR #6, @FoxesRCool1).
- Server: a streamed answer to `response_format` `json_object` / `json_schema` is cut down to the JSON
  too: the opening code fence and anything after the value are not sent (public PR #7, @FoxesRCool1).

## 0.1.0 (2026-12-10)

The first version meant to be installed by others (section U of `TODO.md`, after issue #1).

- The benchmark runs from a clone: the prompt files of the protocol are in `bench/workloads/`.
  `bench-endpoint --no-warmup` no longer reads the warm-up prompt, the runner defaults to the server's
  port 8090 and has `--help`.
- The model is found in `./models/`, `~/.local/share/amd-engine/` or `~/Downloads/`, or named with
  `--model FILE` / `AMD_ENGINE_MODEL`. No path of the development machine is left in the server, the
  tools or the tests.
- `crimson server --help` and `--version`; an unknown option is refused instead of ignored.
- `--device INDEX|NAME` and `--list-devices`; missing Vulkan extensions are named in the error.
- A model file of another quantisation is refused when it is opened; `crimson info` and `/v1/models`
  say which revision of the MTP block a file carries.
- `--ctx 16384` and `--ctx 32768` (not measured yet).
- `cargo test --workspace` passes without the model files.
- `LICENSE` and `THIRD-PARTY-NOTICES.md`.
