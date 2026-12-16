# Tool routing report

Measured 15 and 16 December 2026 on the RX 7900 XTX with Qwen4-35B-A3B UD-IQ4_XS.
[Contract](tool-routing-contract.md) · [Bars and boxes](../todo/2026-12-15-tool-routing.md) · [All numbers](tool-routing-results.json)

## Result

**If the whole catalog fits, show all of it and never change it.** That solved the most tasks: 24 of 24 with 92 tools,
and 55 of 67 BFCL requests with 188 functions (33,700 prompt tokens), against 47 to 50 with five selected tools. It
costs one longer prefill per conversation, 1.4 to 1.9 s for the 92 tools. After that the tools are cached.

Selecting tools saves tokens and loses answers, because a tool the search misses is often not looked for. In one trial
the model did not search and reported that there was no security advisory, although a tool would have shown it.

| Part | Verdict | Why |
| --- | --- | --- |
| Registry, schema check, gate | optional | Works, needed for any larger catalog. Off by default. |
| BM25 | optional, the standard search | For catalogs that do not fit. Simple, 1.1 ms p95 at 1,000 tools. |
| Blink and BM25 combined | optional | Finds more, but a gain in correct calls is not shown (+4.5 points, −1.5 to +11.9). |
| Trained head | shadow | Equal to the untrained hybrid on unseen families. Synthetic labels. |
| Cache with a static block (K0) or handles (K3) | **parity passed at 4K and 32K** | TR10 restored the cold result for every tested pair. Parity at 120K remains open. |
| Cache: new selection per step (K1) or per task (K2) | deferred | About six times the prefill at 120,000 tokens. |

## Selection without the model

Share of requests for which every needed tool is among five shown ones.

| Data | Requests | BM25 | Blink | Hybrid | Trained |
| --- | ---: | ---: | ---: | ---: | ---: |
| Own, unseen tool families | 71 | 53.5% | 71.8% | 74.6% | 76.1% |
| of these German / English / hard | 24 / 24 / 23 | 54 / 79 / 26 | 75 / 88 / 52 | 79 / 88 / 57 | 83 / 88 / 57 |
| BFCL `multiple` and `live_multiple`, 889 functions | 471 | 86.0% | 85.4% | 88.5% | not run |

On the own data the hybrid leads BM25 by 21 points (95% interval 13 to 34, 6 groups). On BFCL it leads by 2.5 (0.4 to
4.5), and Blink alone does not lead. The own requests contain German, typing errors and indirect wording, BFCL is
plain English. The own data was written by the same author as the code, so BFCL is the better guide. 782 BFCL requests
were left out because their function exists in several versions under one name.

The trained linear head won 1 request against the hybrid, lost 0 and tied 70. Three seeds each for a linear and a small
neural head, chosen on a separate calibration split.

| Cost, one CPU thread, 1,000 tools | BM25 | Hybrid | Trained | Bar |
| --- | ---: | ---: | ---: | ---: |
| p95 per request, warm | 1.1 ms | 1.6 ms | 2.0 ms | 10 ms |
| Memory added by the process | 6 MiB | 139 MiB | 139 MiB | 200 MiB |

The first request of a process that uses Blink waits about 175 ms for the weights. No VRAM is used.

## Agent tasks on the card

Twelve local development tasks, two seeds, random order, 120 s limit. Eight tasks need a catalog tool. No trial failed
for technical reasons, no forbidden tool was called, and no tool was called where none was needed.

| Arm | Solved | With catalog tool | Mean time | Searches | First prompt |
| --- | ---: | ---: | ---: | ---: | ---: |
| R0, base client | 10/24 | 2/16 | 2.64 s | 0 | 764 |
| A, core only | 8/24 | 0/16 | 1.94 s | 0 | 754 |
| **B, everything** | **24/24** | 16/16 | 2.24 s | 3 | 7,697 |
| C, BM25 | 23/24 | 15/16 | 2.13 s | 13 | 1,325 |
| D, Blink | 22/24 | 14/16 | 2.16 s | 10 | 1,335 |
| E, hybrid | 23/24 | 15/16 | 2.32 s | 9 | 1,340 |
| E with handles (K3) | 23/24 | 15/16 | 2.17 s | 23 | 1,033 |

Twelve tasks cannot separate arms that differ by one or two. R0 and A lack the catalog, so they show what the tools
are worth, not what routing is worth. R0 solved two of the eight by guessing the fix from the code, and said so.

Qwen mostly used handles from a search result correctly. One K3 trial (`manual-limit`, seed 11) ran into the round limit
after six refused calls. The second card run failed on it in the same way and kept the texts: five times an unknown
handle, once no handle, and five searches over the limit. The two messages pointed at each other, "call tool_search
first" and "use the visible tools", so there was no way on. Both now name the handles that work. A model-free test covers
it. **The fix has not run on the card**, and why the model wrote a wrong handle is open.

## BFCL calls on the card

Official data and checker, temperature 0, low effort. **An open sample, neither a blind test nor a leaderboard run.**

| Candidates | Correct | Median prompt |
| --- | ---: | ---: |
| As supplied by BFCL | 117/150 | 514 |
| All 188 functions of the sample | 55/67 | 33,698 |
| Five by BM25 | 47/67 | 981 |
| Five by Blink | 49/67 | 1,003 |
| Five by the hybrid | 50/67 | 1,022 |

BM25 is worse than showing everything (−11.9 points, −20.9 to −4.5). For the hybrid the interval ends at zero (−7.5,
−14.9 to 0.0). The needed function was missing for 6 requests with BM25 and 3 with the hybrid, and none of those was
answered correctly. The primary comparison, hybrid against BM25, stays open: 4 won, 1 lost, 62 tied. 67 instead of the
planned 80 requests, for the same version conflicts as above. In the supplied setting the model called a function in 13
of 40 cases where none fits.

## KV cache

The tool block is the start of the prompt. With a selected set, any change to it left at most about 1,400 common tokens,
below the first usable checkpoint, so everything is evaluated again. Six turns with changing subjects, measured twice:

| Strategy | Requests | 4K total | 32K total | 120K total | of which after the first request |
| --- | ---: | ---: | ---: | ---: | ---: |
| K0, everything, static | 11 | 3.0 s | 9.5 s | 29.8 s | 0.6 s |
| K1, per step | 12 | 8.3 s | 50.5 s | 191.7 s | 164.2 s |
| K2, per task | 12–16 | 7.5 s | 44.6 s | 168.0 s | 140.4 s |
| K3, fixed core and handles | 16 | 2.2 s | 8.1 s | 28.8 s | 1.3 s |
| K2+K3, handles from 8,192 tokens | 12–16 | 9.0 s | 8.4 s | 29.1 s | 1.3 s |

These prefill times predate TR10. The new policy can reread more tokens on a follow-up. K3 needs about five
more model rounds than K0 for its searches. Actual prompt lengths range from 119,000 to 126,000 tokens in the
last column. First requests that found an earlier conversation are left out,
which leaves one cold start instead of two for K0 at 120K and for K2+K3. Prompts equal the official template character
by character in 63 of 63 cases.

### Cache parity (T20)

The bar, fixed before the first run, allows no difference in tool calls between reused and cold inference that
a repeated cold run does not show as well. The comparisons use greedy decoding with at most 160 tokens.

| Comparison | Pairs | with reuse | different text or call | different call |
| --- | ---: | ---: | ---: | ---: |
| Card run 1, against `cache_prompt: false` | 100 | 74 | 12 | 7 |
| Card run 2, against a cold start with the same options | 94 | 74 | 6 | 3 |
| TR10, same 94 pairs with matching prefill batches | 94 | 74 | 0 | 0 |

The first reference was a flaw of the test design. Before TR10, `cache_prompt: false` skipped the header cuts.
With the same options on both sides all 20 pairs without reuse were equal, including the four that differed
in the main part of run 1.

In the six remaining pairs from run 2, a repeated cold run and `cache_prompt: false` agreed. The reused run differed.

| Strategy | Prompt | Step | Cold | Reused |
| --- | ---: | ---: | --- | --- |
| K0 | 4K | 8 | one sentence | the same sentence, one clause worded differently |
| K0 | 4K | 9 | calendar for 2026-07-16 | calendar for 2026-05-14 |
| K2 | 32K | 12 | a summary | same facts, worded differently |
| K3 | 4K | 9 | calls a tool by its handle | searches again first |
| K3 | 32K | 9 | search "read a ticket by id" | search "read a single ticket by id" |
| K3 | 32K | 12 | a summary | the same, with one name set as code |

K0 keeps a fixed tool list, so the calendar call demonstrates the problem without routing. The question
says "Thursday" and the prompt holds no date, so both dates are guesses.

**TR10 identified the cause on the local XTX.** The original reuse policy reproduced all six differences.
The [engine test](../crates/engine/src/spec/machine/replay.rs) recorded the batches actually run across the
conversation. It then started each prompt from token zero with those batch boundaries, using single steps
for the gaps, including previously generated tokens. All six replays matched the reused run in every output
token and every bit of the first-token logits. Changing the prefill batches and the positions evaluated by
steps sufficed to reproduce the differences without reading any stored state. With the fix enabled, all
six requests reused a checkpoint and matched the ordinary cold run on both bitwise checks.

For example, the original K0 calendar request resumed at 11,848. Several short batches and single steps
had already split what a fresh run processed together. The fix resumes at 11,568 and evaluates the final
303 prompt tokens again. That restores the cold call while keeping most of the prompt cached.

For greedy text requests with tools the engine checks each live, parked or other resident prefix against
the cold batches, including header boundaries. It saves a checkpoint before the final batch so an append
can usually start there. Only the engine test can override the cuts.

**The original bar passed.** The server returned the same text and calls on all 94 pairs, including all
74 original cache hits. On those hits it reused 1,527,722 of the previous 1,560,281 tokens (97.9%).
The median extra prefill was 357.5 tokens per hit, with a range of 0 to 1,066. This comparison used one
slot, no parking, batches of up to 1,024 tokens and the saved 4K and 32K requests.

## Status

| Status | IDs |
| --- | --- |
| PASS | T01–T17, T19–T24 |
| UNTESTED | T18 covers changes to sessions, adapters, MTP and images. Also open are parity at 120K, 256K prompts and two slots. |
| BLOCKED | Terminal-Bench, SWE-bench Live, ToolBench, τ-Bench: no task data, no download ordered. Blind holdout: needs an independent operator |

T02 and T15 are also covered by Rust tests. `--direct-intents` routed all 163 direct lines and none of 140 tasks, but
rules and lines have the same author.

Except for TR10, the card numbers predate the merge of `harness` 15c0d39 and the handle fix. After the merge the
model-free suites pass, and with routing off the client sends the same bytes as `harness` 15c0d39 (T01).

## Repeat

```sh
./tools/tool-routing/run doctor --offline
./tools/tool-routing/run test --suite all
./tools/tool-routing/run train --seeds 11,29,47
./tools/tool-routing/run compare --split validation --arms C,D,E,F
./tools/tool-routing/run cache
tools/tool-routing/card.sh runs/tool-routing/NEW            # local XTX, about 45 minutes
tools/tool-routing/card.sh runs/tool-routing/NEW-control control
python3 -B tools/tool-routing/analyze.py runs/tool-routing/NEW
python3 -B tools/tool-routing/analyze.py runs/tool-routing/NEW-control
./tools/tool-routing/run report
```

Build the client and the ranker with `--features cli/blink,routing/blink`. Without it Blink modes fall back to BM25 and
say so. The card script refuses such a build. Raw data, the trained bundle and the BFCL package (2026.3.23, Apache-2.0)
stay in the ignored `runs/tool-routing/`.

To repeat TR10 independently, keep the original requests under `runs/tool-routing/cache/` and use fresh
output directories for each run. The server stage uses
the local XTX guard and the saved requests directly. It needs no ranker or agent. Run `report` only with
the other aggregate files in place.

```sh
TEST=$(cargo test --release --locked -p engine --lib --no-run --message-format=json |
    python3 -c 'import json,sys; print(next(x["executable"] for x in map(json.loads,sys.stdin) if x.get("executable")))')
PF_MAX_TOK=1024 HARNESS_CLI="$TEST" bash tools/decision/xtx.sh native runs/tool-routing/NEW-cuts \
    "$TEST" tool_cache_cuts --ignored --nocapture --test-threads=1
cargo build --release --locked -p server --target-dir target/tr10
install -D -m 755 target/tr10/release/amd-engine-server runs/tool-routing/bin/server
tools/tool-routing/card.sh runs/tool-routing/NEW-tr10 tr10
python3 -B tools/tool-routing/analyze.py runs/tool-routing/NEW-tr10
```

**Switch off:** leave out `--tool-routing` and `--direct-intents`. What does not work well yet is listed as
[TR11–TR18](../todo/2026-12-15-tool-routing.md#open-findings--tr11tr18).

## Sources

[Blink](https://huggingface.co/minishlab/blink-multilingual-64M-int8) at the revision pinned in `crates/decision`.
[BFCL](https://gorilla.cs.berkeley.edu/leaderboard.html) through the official package. Official Qwen4 template, SHA-256
`33d8fe1c…`.
