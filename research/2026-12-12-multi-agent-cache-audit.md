# Multi-agent cache audit, 12 December 2026

**A child request can make a 250,000-token parent expensive to resume. It cannot give that parent a larger context.** The server receives separate prompts. It has no parent ID, child ID, or instruction to preserve the most expensive conversation. A running generation has protection against slot reuse. An idle parent waiting for a tool result does not.

This review covers MA2, MA3, MA5 and the adaptation of [PR #9](https://github.com/Maggus407/AMD-XTX-Qwen4-Engine/pull/9). The PR makes existing limits configurable. Most of the behavior below comes from the surrounding engine.

## Walkthrough with a nearly full parent

These values use Q8 with no environment overrides. Read the actual settings from GET `/v1/models` under `data[0].meta.engine` (`seq_ctx`, `kv_hot`, `seqs`, `park`, `park_budget_bytes`, `host_cache_budget_bytes` and `resident_host_kv_bytes`).

| --ctx | --seqs | Maximum context per request | KV positions on card per sequence | Effect |
|---:|---:|---:|---:|---|
| 131072 | 1 | 131072 | 131072 | A different conversation can park the current one by copying KV. |
| 131072 | 2 | 65536 | 65536 | A 120K parent is rejected even with the second slot empty. |
| 262144 | 1 | 262144 | 106496 | A 250K parent hands over its host KV blocks when parked. |
| 262144 | 2 | 262144 | 41984 | A 250K parent and a 12K child can both stay resident. Parking a third conversation can put pressure on either. |

[Capacity calculation](../crates/engine/src/attn/room.rs) · [Request limits](../crates/server/src/api/prepare.rs) · [Routing](../crates/engine/src/spec/route.rs) · [Resuming](../crates/engine/src/spec/resume.rs)

1. **The parent finishes a tool call.** The client launches a child. If it sends a compact task, the child has its own output allowance. If it copies 250,000 tokens into the child's rendered prompt, the child has at most 12,144 tokens left, even if all the history is cached. Include template, tools, images and prior output in that calculation.
2. **The child runs.** With one resident slot it waits for active work. A distinct short prompt normally parks a long parent and starts from scratch or a shared checkpoint. With two slots, text requests that use caching can overlap after the first prompt finishes. The scheduler normally favors the first answer for 256 generated tokens before interleaving pending prefill. Image requests and requests with caching disabled run exclusively. A third job waits. Eight shared POST admission permits cover preparation and work in flight. A further request can get HTTP 503. See [jobs](../crates/server/src/engine_worker/jobs.rs), [pair scheduling](../crates/engine/src/spec/machine/pair.rs) and [admission](../crates/server/src/api.rs).
3. **The parent comes back.** The client must send the desired history again. The engine compares token prefixes. It can reuse live state, restore a checkpoint, copy a resident prefix or retrieve a parked entry. A lost cache normally costs prefill time. Missing messages cannot be reconstructed from parked state. The final prompt token still needs decoding.
4. **The result pushes the parent over its limit.** A rendered 250,000-token history plus 10,000 new tokens leaves at most 2,144 output tokens. Adding 13,000 instead reaches 263,000 and fails before scheduling. The client must shorten the result or compact history. Editing early messages can make most cached tokens unusable. Reserve space for both the tool result and the next answer before delegating.

## How a parent disappears

Assume one slot, caching enabled, enough free host memory, different prompts without a useful shared checkpoint, and every displaced conversation long enough to park. A, B and C denote separate requests.

| Sequence | What happens |
|---|---|
| A 250K → B 12K → A | A can return from the shelf. B can take its place. The departing A does not count against B's final budget. |
| A 250K → B 180K → A | Direct exchange can work. A and B can trade host blocks because A immediately leaves the shelf. |
| A 250K → B 180K → C 12K → A | Parking B while starting C forces A off the shelf. Increasing both flags to their maxima cannot change this. The **outgoing B** triggers it, even though C is tiny. |
| A 250K → four distinct 12K children → A | With three parking slots and plenty of bytes, parking child three for child four evicts idle A by recency. A larger count can help here. |
| A → a child that continues almost all of A's prompt | The router can classify it as a continuation even with an empty second slot. Earlier matching checkpoints may survive, but the original branch has no dedicated copy. |
| A → B with caching disabled → A | The server tries to park A before clearing the live record and running B in a temporary session. A refusal sets `park_refused`. A fatal error stops the worker. |
| A → idle unload → A | Unloading destroys the session. A starts cold regardless of the limits. |

**The tiered limit is global to the session.** A sequence strictly longer than its GPU ring hands over its host planes. The shelf permits one such entry. At two slots the threshold drops to 41,984, so even a 50K conversation can compete with a 250K one when displaced. An unrelated third request can displace an idle parent from a resident slot, but the parent can still survive on the shelf. A later handover puts that parked parent at risk. An early branch from a parked parent can also consume it when both the parked and current sequences need handover. See [handover](../crates/engine/src/decode/ckpt/park.rs), [victims](../crates/engine/src/spec/shelf.rs) and the `stays` condition in [resume](../crates/engine/src/spec/resume.rs).

**Small branches have exceptions.** A parked or forked checkpoint must improve on the live start by at least 1,024 tokens. The normal live departure test requires divergence before the old prompt's last token and at least 1,024 positions lost from the live state. Sharing the prior prompt but changing a long generated answer can bypass parking. An edited tool definition near the beginning can defeat reuse altogether. Neither `--park 0` nor `cache_prompt: false` flushes every other conversation.

## Findings in priority order

### 1. Fixed in the working tree — GPU errors during parking

[Session::park_live](../crates/engine/src/spec/session.rs) previously returned false on any checkpoint or parking error. [Run::start](../crates/server/src/engine_worker/run.rs) then cleared the session and continued. Both cached and uncached requests also treated a failed host heap query as a refusal.

One concrete failure chain is a successful host buffer exchange followed by failed command recording in the former `park_handed` path (now `park_with`). [Decoder::rerecord](../crates/engine/src/decode/step.rs) clears the step command before attempting recording. A later plain step unwraps it. A panic is possible if execution reaches that step without a successful re-record. This is a source-level failure path, not an observed device failure.

**Fix.** Both paths now call `Session::park_current`. Disabled parking and short sequences return `Skipped`. Capacity limits and explicit host budget refusals return `Refused`. A completed handover or copy returns `Parked`. Failed heap queries, Vulkan errors and other unexpected failures propagate to the worker before another generation starts. The worker tears down the decoder and refuses subsequent work until the server restarts.

**Regression tests.** All three passed on the RX 7900 XTX and the R9700. [A test-only recording failure](../crates/engine/src/decode/step.rs) after a real host-block swap propagated to the caller. The test confirmed the command was absent, the incomplete sequence never entered the shelf and the host buffer count and bytes returned to their initial values after teardown. [cache_prompt_reset](../crates/engine/tests/spec.rs) covered all three successful outcomes. In [park_refused](../crates/engine/tests/session_edge.rs), the earlier conversation reused 2,474 of 2,474 expected tokens and matched the fresh run's tokens and logits.

**HTTP checks on the RX 7900 XTX.** A separate test build injected a recording error immediately after the host buffers changed. Each run started with a 4,622-token parent that crossed a 4,096-position GPU ring and returned HTTP 200. With both `cache_prompt: false` and `cache_prompt: true`, the child received HTTP 500 and the next request received HTTP 503. In each run the model unloaded, the queue was empty and the driver reported no GPU reset.

### 2. Fixed in the working tree — refusals could degrade unrelated conversations

The old code removed checkpoints and evicted other entries before allocating the new payload. At `--ctx 131072 --kv q8 --park-budget 1`, 120,000 positions already cost 1,521,120,000 bytes for KV, pooled keys and IDs alone. The replacement cannot fit even without checkpoints.

[The planner](../crates/engine/src/spec/shelf.rs) checks the minimum charge, accounts for returns and mandatory evictions, then removes only enough unprotected checkpoints to fit. [The decoder](../crates/engine/src/decode/ckpt/park.rs) reserves the new buffers before the end checkpoint. The shelf changes only after success. An outgoing or returning tiered entry can donate its planes. The host check requires room for the temporary overlap of packed buffers, so under tight RAM pressure the engine may refuse a park it previously attempted by first discarding other conversations.

On the RX 7900 XTX, [park_refused](../crates/engine/tests/session_edge.rs) preserved the live checkpoint list and parked bytes across both impossible-budget and forced host refusals. The cached refusal reported no thinning or eviction. With a 4,096-position ring, `parked_branch` reused 11,611 of 11,611 parent tokens and 5,618 of 5,618 child tokens. Both matched fresh tokens and logits. The simulated recording failure test still passed.

### 3. Fixed in the working tree — checkpoint ownership

Incoming system and tool boundaries previously replaced the outgoing sequence's metadata before routing. [Session](../crates/engine/src/spec/session.rs) now stages incoming boundaries until the engine knows which prefix the request will reuse. [Resident switches](../crates/engine/src/spec/route.rs), forks and [parked restores](../crates/engine/src/spec/resume.rs) carry the sequence's own header boundaries and recent prompt ends. A retry preserves the prior distinct prompt end. Parking protects these checkpoints and the live resume position even when all 24 slots are occupied.

On the RX 7900 XTX, [checkpoint_ownership](../crates/engine/src/spec/session/tests.rs) alternated three different headers on two seats. With space for exactly five checkpoints, the parent retained both headers, both prompt ends and the sequence end. Its retry reused 26,000 tokens and reproduced its tokens and logits. [header_points](../crates/engine/tests/session_edge.rs) reused 4,091 tokens and matched the fresh run with identical chunk boundaries. Changing the chunk boundaries changed four of eight generated tokens in the separate control.

### 4. Fixed in the working tree — parking events and request totals

[Request timings](../crates/server/src/api/report.rs) now include ordered `cache_events`. A parking event records the outcome, reason, token count, handover mode, unthinned charge, existing shelf bytes, budget, thinning and changes to prior entries. Evictions record the victim length. A restore distinguishes a copied branch from one that consumed the original sequence. The totals cover parking before a cold request and [both stages after a forced reasoning close](../crates/server/src/budget.rs). The original prompt's reuse and prefix counts remain unchanged.

On the RX 7900 XTX, a streamed cold request reported the 4,622-token conversation displaced by a tiered handover. A different branch reused 2,048 tokens of a 6,522-token conversation and consumed the original. Its restore showed `branch: true` and `retained: false` with `evicted_n = 0`. The next request reused all 5,121 expected tokens of the other conversation.

### 5. Fixed in the working tree — host cache memory beyond the shelf

At Q8 and 262,144 positions, each set of host planes costs 11 × 2 × 544 × 262,144 bytes = 2,992 MiB. Two resident sets and one parked or spare set total **8,976 MiB**, before packed payloads and checkpoints. The optional [host cache budget](../crates/engine/src/decode/cache.rs) limits resident, spare and parked planes, packed cache buffers, and active, free and parked checkpoint buffers. It accounts for temporary overlap. The existing 4 GiB heap reserve also applies. Only unused buffers can be reclaimed to relieve pressure.

`--host-cache-budget` is independent of the existing shelf budget. It measures requested buffer sizes. Token ID vectors still count toward the shelf budget. Model pages, allocation overhead, other server memory and other processes require their own headroom. The [server guide](../docs/server.md#sizing-the-multi-agent-cache) describes the two limits and the `cache_memory` snapshot.

[host_cache_pressure](../crates/engine/src/spec/session/tests.rs) verified rollback when the destination fit exactly but the final checkpoint did not. The original slot list survived. With one additional checkpoint of room, the park succeeded and the original answer and logits were reproduced. Extending the conversation reclaimed 748 MiB of idle planes. The decoder's byte count matched the change in Vulkan host buffers and teardown restored the starting count.

The RX 7900 XTX HTTP tests used Q8, 65,536 positions and a 4,096-position ring. With a 1 GiB host cache cap, a streamed cold request reported `host_cache_budget`, the worker continued and the original prompt ran cold again. With two seats and a 2 GiB cap, the second conversation reused 4,521 of 4,521 tokens after a refusal on the other seat. A 3 GiB cap allowed the handovers, evictions and branch restore in finding 4. Every snapshot reconciled with its buffer components and each peak stayed within the cap.

## Verification and release gates

**Near-full parent on the RX 7900 XTX.** The current server ran the repository's `long250k` workload over HTTP at `--ctx 262144 --kv q8 --host-cache-budget 12`, one resident sequence, the default 106,496-token ring and the default shelf limits. The child was a separate, synthetic 12,000-token prompt. Both used greedy decoding with four output tokens. The parent produced the same response on both returns, including after reusing a spare set of planes. No attempt was refused and no entry was evicted. The peak over the entire run was 8,655,400,768 bytes (8.06 GiB) for host cache buffers. This is a correctness test. The server could not lock the n-gram table under the shell's memory lock limit.

| Request | Reused prompt tokens | Prompt tokens decoded | Parked or spare planes |
|---|---:|---:|---|
| Parent | 0 | 249,978 | None |
| Child | 0 | 12,000 | Parent, 2,992 MiB |
| Parent | 249,977 | 1 | Spare, 2,992 MiB |
| Child | 11,999 | 1 | Parent, 2,992 MiB |
| Parent | 249,977 | 1 | Spare, 2,992 MiB |

**Two resident sequences on the RX 7900 XTX.** [two_resident](../crates/engine/tests/session_edge.rs) ran with `MA2_SEED=1` and `MA2_SEED=5`. Each ran 20 alternating appends and 44 mixed requests against solo controls. Both runs matched the reuse counts, tokens and available first-token logits. The first mixed run made 30 switches, 13 parks and one fork. The second made 32 switches, 17 parks and one fork. Seed 5 cancelled one request in each conversation before prompt decoding, two after a park and restore. [two_agents_equal_solo](../crates/engine/tests/duo.rs) also matched tokens and first-token logits in all eight paired scenarios, including seeded sampling, a stopped stream and an arriving prompt beside a running answer.

- `./check.sh --offline --locked` passed formatting, file-length checks, Clippy and 171 workspace tests on the final source snapshot. Another 118 opt-in tests and probes were ignored. GPU tests are opt-in and were run separately. No reset or ring timeout appeared in the local GPU test logs.
- Ran `cargo test --release -p engine --lib two_sequences_share_one_cache -- --nocapture`. Confirmed both Q8 ring sizes above.
- A temporary Rust probe used the working copy's `victims` function and checked 549,180 cases against all possible removal subsets. Shelf sizes 0–4, entry sizes 1 or 3 units, zero or one handed entry, every protected index or none, leaving or staying, incoming sizes 1/2/4, both handover modes, limits 0–5 and budgets 0–14. Feasibility, count, byte cap, protection, unique ascending indices and at most one handed survivor all passed. This checks the policy once sizes are known. It does not test Vulkan, allocation failure, thinning or optimal victim choice.
- The permanent `last_context_position_and_independent_child` test using the real tokenizer and [scripted HTTP worker](../crates/server/tests/http.rs) requested 4,096 output tokens with rendered lengths C−1 and C at C = 65,536, 131,072 and 262,144. All three C−1 requests reached the worker with one token allowed and returned `length`. All C requests returned HTTP 400 `exceed_context_size_error` before the worker. A following short request got all 4,096 tokens of allowance in each case.
- The archived MA5 three-agent replay completed 39 requests in 65.03 s with no errors and 946 reread tokens summed across agents. MA3 paired generation reported matching tokens on short prompts. [Earlier 200K handover](../TODO.md#L3595) tested a single long cache. These are separate workloads on earlier builds. The contributor's 2.4× result cannot be assigned to this working copy.

## Additional release checks on the local XTX

The [reproduction guide](../tools/multiagent/README.md) lists the exact server configurations.
Each release build used the locked offline workspace and a new source directory and target
directory. The inputs included uncommitted code and new modules. The SHA-256 manifests
were checked against the working files. These are working-copy builds. Publishing the old
HEAD would omit this code.

### Long conversations and a third caller

A was the 249,978-token rendered workload, B was a synthetic 180,000-token prompt
and C contained 2,000 tokens. Each response had four greedy tokens. Every return
matched the corresponding initial response. These HTTP checks compare text and
reasoning, without exposing logits. Both configurations used Q8 at 262,144 and the
default three-entry, 4 GiB shelf.

| Request | One resident, 12 GiB cap | Two residents, 16 GiB cap |
|---|---|---|
| A → B → A | A reused 249,977, 107 ms to first token | A reused 249,977, 34 ms |
| B again | B reused 179,999, 77 ms | B reused 179,999, 18 ms |
| C | Parking B evicted A via handover | A parked, B remained resident |
| A again | 249,978 decoded, 61.28 s | 249,977 reused, 818 ms |
| B again | 179,999 reused | 179,999 reused |
| Host cache peak | 9,755,656,960 bytes | 12,959,210,240 bytes |

The two runs used successive isolated builds, with the worker-loss fix in the second.
The model's n-gram table could not be locked under the shell's memory lock limit.
The timing samples show the cost of replay in these runs. They do not establish a
speedup or isolate the effect of the slot count. The two-slot peak exceeded 12 GiB.

The final server build repeated the two-slot scenario. A resumed in 77 ms after C,
B in 43 ms, with the same reuse counts and buffer peak. The difference from the
earlier 818 ms illustrates why a single latency observation needs context. The
test then submitted a fresh 12,000-token child while A was generating, and
repeated this with both prompts resident. Both times the two requests were in
flight together and used separate slots. The parent reused 249,977 positions on
each call. The child reused zero, then 11,999. The 64-token parent and 16-token
child responses matched their respective solo responses. This verifies HTTP
overlap and output parity. The scheduler can defer a new child's prefill while
the parent is still producing a short answer.

### Disconnects and failure handling

Dropping a scripted worker with one job in hand and seven queued left the pending
counter at eight. The new [regression test](../crates/server/tests/http.rs) checks
zero pending, eight failures, and HTTP 503 with the actual worker-gone reason on
the next submission. The worker now also clears its loaded flag on unwind and
returns the original failure to a job waiting behind a preloaded generation.

The [live disconnect test](../tools/multiagent/chaos.py) passed on the subsequent
build with partial-prefill accounting. Of a 55,022-token prompt, 16,384 tokens
were decoded before the client disconnected. The retry reused exactly 16,384.
Three bursts each filled eight permits and received six HTTP 503 responses.
All 48 accepted requests drained, with 28 client disconnects and zero engine
errors. After closing both active streams, the queue reached zero in 51–65 ms
at a 50 ms polling interval. The surviving 96-token answers and retries matched
the solo controls. The test drives a one-token reasoning budget. It does not
synchronize a disconnect to a particular GPU instruction.

### Exact boundaries

All 27 requests in [edges.py](../tools/multiagent/edges.py) passed with one seat,
a 4,096-position test ring, Q8 and 65,536 positions. A sequence left at 1,023
positions was skipped. At 1,024 and 1,025 positions it was copied. The retry
needed a checkpoint worth at least 1,024 tokens to restore. At 1,027, 1,028
and 1,029 positions the respective reuse counts were 0, 1,024 and 1,025.
At 4,095 and 4,096 the engine copied the sequence. At 4,097 it handed over
the host planes. The three retries decoded one token each. All responses
matched their original greedy controls.

### Repeated traffic

The [soak workload](../tools/multiagent/soak.py) runs four rotating longer prompts
and a pair of simultaneous requests with a forced reasoning budget. The first run
stopped when the desktop became active for two minutes. It completed 118 cycles
(944 requests, 708 parks, 587 restores and 118 evictions). Active time after five
warmup cycles was 186.75 seconds. The host cache peaked at 3,118.67 MiB against a
4 GiB cap. Early and late medians over 22 cycles were 338.9 and 413.8 MiB anonymous
memory, 19 and 19 file descriptors, 42 and 42 threads. Those samples establish
short-run behavior only.

A second run stopped for the same reason after 354 cycles (2,832 requests,
2,124 parks, 1,767 restores and 354 evictions). Active time after warmup was
571.43 seconds. The 69-cycle windows had median anonymous memory of 402.0 and
415.8 MiB, paired throughput of 240.2 and 239.6 tokens/s and cycle times of
1.634 and 1.639 s. Neither partial run counts toward the duration target.

The third run checked for idle before each request or pair. It stopped for
integration after 469 completed cycles on one loaded server (3,752 requests,
2,814 parks, 2,342 restores, 469 evictions). Active time after warmup was
761.08 seconds, with 2,654.26 seconds of wall time through the last full cycle.
Median paired throughput in the first and last 92 measured cycles was 239.3
and 239.6 tokens/s. Anonymous memory rose from 402.8 to 416.5 MiB, the host
cache stayed at 3,118.3 MiB and the descriptor count stayed at 19. These
observations cover only the short runs.

On 12 December 2026 the remote RX 7900 XTX completed the full test with one
loaded process. The build used the working tree at `e3c66ed` with blocking
waits, two Rayon threads and automatic clocks. The client used the same
4,096-position ring, two Q8 slots of 65,536 tokens each and a 4 GiB host cache
cap. Five warmup cycles preceded 7,200.00 seconds of measured traffic. All
3,511 cycles including warmup completed in 7,226.78 seconds. The client
verified both seats and the replayed answers throughout. The server recorded
28,088 requests, zero failures and no pending work at the end. There were
21,066 parks, 17,552 restores and 3,511 evictions. Peak host cache use was
3,118.67 MiB.

| Median over 701 measured cycles | First fifth | Last fifth |
|---|---:|---:|
| Cycle time (s) | 2.053 | 2.055 |
| Paired throughput (tokens/s) | 184.25 | 184.16 |
| Anonymous memory (MiB) | 210.32 | 210.34 |
| Host cache (MiB) | 3,118.33 | 3,118.33 |
| VRAM (MiB) | 20,245.39 | 20,245.39 |
| GTT (MiB) | 3,151.49 | 3,151.49 |
| File descriptors | 19 | 19 |
| Threads | 15 | 15 |

All drift checks passed. The container did not expose the host kernel log.
Two resident sequences remain opt-in.

**Outstanding XTX stress tests.** Use identical prompts, seeds and chunk boundaries for solo and interleaved controls. Compare resumed tokens and first logits, and separately record changes in chunk boundaries. Test both slot counts, default settings and increased count and budget separately.

| Stress case | What to verify |
|---|---|
| 250K parent, 12K child, two resident slots | Compare first-token logits against solo runs. The HTTP text and reasoning checks passed. |
| Ring length −1, equal, +1 and near 131072 | Confirm copy versus handover, slot invalidation and attention kernel transitions in paired and solo runs. |
| Divergence 1023/1024/1025 positions behind a checkpoint | Check routing and re-read length on each side of the swap threshold. |
| Cancel during child prefill, a shared round or forced reasoning close | Parent continues correctly. Retry the child, then verify both histories and cleanup. |
| Long parent with four children, returning in different orders | Compare count pressure, byte pressure and handover pressure. Track host heap, spare blocks, queue delay, first-token latency and reread tokens independently. |

For a near-full parent, prioritize bounded child results and context headroom. For repeated long-parent workloads, evaluate an explicit parent retention hint or eviction based on measured replay cost. Retention needs a fallback when a second handed sequence cannot coexist. Preserving the parent and declining to park a cheaper child is one option.
