# Which answers fail at long context on the RX 7900 XTX?

**LQ1 baseline · 12 December 2026 · Qwen4-35B-A3B UD-IQ4_XS**

**Collecting several facts and following references are the clearest weaknesses in this test.** On the 200 development questions the published server returned 199 valid arrays and 99 exact answers. Of 160 questions with a nonempty answer, 74 received an empty array. A system that always answered `[]` would get 40/200. Keep the absent and present scores separate.

This establishes a reproducible baseline for the [quality roadmap](../todo/2026-12-12-long-context-quality.md). Nothing in these tests identifies a faulty attention head. The next step is LQ2, comparing the worker's token IDs with the native template before attributing failures to sparse attention.

## Results

Each column counts a case only once. The second launch of each configuration reproduced every answer, finish reason, generated length, prefix-cache count and pair of draft counters. The 200 development cases, 200 compact controls, 50 tiered cases and nine immediate cache repeats give **459 matched pairs, 918 measured requests**. All 18 cold-to-warm checks reproduced the original answer within their run. A separate 200-question holdout was tokenized and locked without running inference.

| Task | 25K–128K development | Compact control | Separate 256K archive |
|---|---:|---:|---:|
| Single value | 34/40 | 16/40 | 9/10 |
| Absent value | 36/40 | 40/40 | 5/10 |
| Several values | 3/20 | 1/20 | 2/5 |
| Similar names | 12/20 | 2/20 | 4/5 |
| Highest revision | 6/20 | 12/20 | 3/5 |
| Paraphrased event | 2/20 | 2/20 | 0/5 |
| Alias to function result | 2/20 | 6/20 | 4/5 |
| All direct callers | 4/20 | 10/20 | 0/5 |
| **Exact sets** | **99/200** | **89/200** | **27/50** |

For multiple values, the long development runs recovered 12/60 expected items with one extra, giving 20% recall and 92.3% precision. For direct callers they recovered 32/60 with 13 extras, giving 53.3% recall and 71.1% precision. A single correct item cannot pass a three-item question.

For single values, 25K scored 14/20, 80K scored 10/10 and 128K scored 10/10. Each length has its own source slices and questions. The 256K cases also have their own seed and memory layout. Comparing scores across those sizes cannot isolate the effect of length. These are small synthetic workloads with shared archives. They cannot certify the proposed 95–98% targets, establish general codebase recall, or replace a matched reference-engine run.

## Why the short control matters

We removed unrelated library code while retaining the same 115 project records per archive in their original relative order, including all distractors. Questions, answer keys and decoding settings stayed fixed. The resulting archives were about 2,300 tokens. The model got 60 tasks right in both forms, 39 only in the long form, 29 only in the short form and 72 in neither. Shortening the context helped some tasks and hurt others.

**Check the output contract before counting information loss.** Fourteen of 20 short alias questions failed the required JSON shape. Each of those 14 responses contained the correct five-digit value as its only five-digit sequence. The remaining six passed strictly. In the corresponding long questions, two passed and the other 18 returned empty arrays. Across all compact tasks, 16 of 17 malformed replies contained the expected five-digit sequence. This diagnostic never changes the grade. A value inside an incorrectly wrapped answer is evidence worth checking in a trace.

For the first follow-up traces, compare the 18 long alias misses against the two successes and their short controls. Also inspect the first caller case, `dev-0-25000-00`. It emitted all three callers and one extra. The [NR3 diagnostic](../crates/engine/examples/needle_trace.rs) already provides block and likelihood evidence for single values. LQ3 needs to follow each relevant span and each decoy separately.

## Runtime conditions

All six runs used the local RX 7900 XTX with RADV Mesa 26.3.1, high clocks, Q8 K/V, two native MTP draft tokens, single-product F16 prefill, a 2,048-token chunk and one sequence. The binary was built from the source exported as [896c25b](https://github.com/Maggus407/AMD-Engine/commit/896c25bc56f60790ddb4292acdf0c4c833b59961). The benchmark uses greedy decoding, thinking off, an explicit empty-array fallback, a 96-token cap and the existing JSON cleanup. The earlier NR tests used different prompts and grading.

| Actual prompt lengths | First-token time on cold archive, both launches | Median first-token time for other questions, first launch |
|---|---:|---:|
| 24,993–25,009 | 4.96 / 4.96 s | 135 ms |
| 24,965–24,981 | 4.98 / 5.00 s | 131 ms |
| 79,987–80,002 | 16.26 / 16.12 s | 78 ms |
| 127,989–128,005 | 26.48 / 26.04 s | 300 ms |
| 256,002–256,017 | 56.12 / 55.86 s | 703 ms |

Each archive started at zero cached tokens. Other questions reused a common prefix. Checkpoint alignment determines the actual work left, so cached latency can be lower at 80K than at 25K. The 256K runs used a 262,144-token context and an explicit 65,536-cell device ring. Both recorded over 643,000 trunk slot promotions. This demonstrates use of the host tier.

The long development runs used 131,072 context. A separate preload for the short controls was refused by the memory budget before any scored request. The successful controls used 65,536 context. This changes allocation as well as input length. Aggregate peak device usage, including the desktop, reached 23.02 GiB. The server warned that the n-gram table could not be locked into RAM. These short generations are unsuitable for a decode-speed claim. Automatic clocks were restored.

See [the protocol and commands](../bench/LONG-QUALITY.md) and the private raw data, manifests and reproducible reports under `bench/results/lq1-xtx-20261212/`.
