# Block selection and source checks

The next answer-level experiment should compare grouped source excerpts with
an equal-length irrelevant block, then test one verified retry. The selection
test below found no reason to widen the default budget. The verifier caught
some errors cheaply, but 69 of 101 development errors still passed its checks.

## Same-input selection on the RX 7900 XTX

The [new GPU test](../crates/engine/tests/attn_score_mm/selection.rs) compares
the 512 actual block IDs returned by each path. The earlier score test also
compares CPU reconstructions of the selections, allowing small differences.
Each new comparison uses identical f32 indexer queries and f16 pooled keys.
It reads the scores before sliced top-k overwrites them, then checks the
count and ordered IDs against a CPU sort of each path's own scores, breaking
ties by lower ID. This separates selector errors from score differences.

| End position (token count) | Decode scoring | Split prefill rows changed / 64 | Single-f16 control rows changed / 64 |
|---:|---|---:|---:|
| 81,920 | `attn_score` | 0 | 8 |
| 131,072 | `attn_score` | 0 | 7 |
| 262,144 | `attn_score_win`, four columns | 0 | 15 |
| 1,048,576 | `attn_score_win`, four columns | 0 | 6 |

Two fresh processes produced the same counts with Mesa RADV 26.3.1,
`SCORE_MM_KT=1` and high clocks. Every GPU selection agreed with its CPU
check. The single-f16 control swapped one block per changed row. The final
row at each depth matched decode in both prefill modes.

This reuses 64 seeded synthetic queries, including an all-tied row, across
four depths. It exercises ordinary and sliced selection without loading a
model. It does not measure answer accuracy, prove score equality or rule
out a near tie on a real model query. The 1M result is a kernel test only.

After the [local GPU checks](../bench/PROTOCOL.md), run twice in separate
processes and compare the counters with the [recorded runs](../bench/results/qsa-parity-20261217/summary.txt).

```sh
AMD_ENGINE_DEVICE="7900 XTX" cargo test --release --offline --locked -p engine \
  --test attn_score_mm -- --ignored --exact selection::prefill_decode_topk_at_depth \
  --nocapture --test-threads=1
```

## Offline verification on saved answers

[The verifier](../tools/lq_verify.py) checks completion, calls, array shape,
exact types and uniqueness where requested. The benchmark supplies the
operation and identifier already present in each supported question.
It indexes complete constant definitions and release revisions in the input.
A similar name cannot fill in for a missing key. The highest revision must
have one unambiguous value. For callers, aliases, node sets and semantic
search it checks only the output contract. No benchmark rules run in the
agent or server.

The existing grader checks archive integrity. The verifier receives no
answer key or grade. The report counts errors and false rejections after
the decisions. The original requests, grades and holdout are unchanged.

| Saved run | Errors flagged | Correct replies flagged | Candidates for one retry |
|---|---:|---:|---:|
| LQ1 development | 32/101 | 0/99 | 32/200 |
| Same prompts, revised Q8 writer | 34/100 | 0/100 | 34/200 |
| Compact | 65/111 | 0/89 | 65/200 |
| Tiered | 9/23 | 0/27 | 9/50 |
| 32K deployment records, original | 5/5 | 0/2 | 5/7 |
| Same records, grouped excerpts | No errors | 0/7 | 0/7 |

The 32 development flags comprise 18 empty arrays despite a match, nine
wrong values, four answers to absent keys and one malformed array. All 17
malformed compact replies were flagged. These fixtures have complete record
grammars. In an open repository a search miss cannot establish absence.

The [seven paired archives](../bench/results/qi5-20261217/dated.jsonl) are
from the separate R9700 replay study at `190ebd5`, server `c97647b7`.
For each arm the worker ID hash matched the stored request and cache hits
were zero. The compact audit file keeps the requested key order, all
deployment records in source order, reply text, stop, prompt length, ID
hash and prior grade. The check compares integer IDs with the most recent
dated record per exact key. It flagged four stale arrays and one length
cutoff. Grouped replay added 298–302 tokens and passed all seven. These
are related synthetic cases with separate cold requests. No retry ran.

Reproduce the [counts](../bench/results/qi5-20261217/summary.txt) from the
private archives without a GPU, server or weights.

```sh
python3 -IB tools/test_long_quality.py
python3 -IB tools/lq_verify.py | diff -u bench/results/qi5-20261217/summary.txt -
```

## Next comparison

Use the same unmodified history, model and decoding settings in every arm.
Place grouped verbatim records immediately before the question. Preserve
competing revisions and record source offsets. Compare no excerpts, relevant
excerpts and unrelated excerpts matched by rendered token count. Record
the actual common token prefix and cache hits. Keep new examples separate
from these seven.

On flagged replies append the exact failure and verified source lines once.
Compare with an independent second sample on the same flagged cases under
the same token cap and a predeclared answer selection rule. Count regressions,
recovered answers, prompt and generated tokens, cache hits and elapsed time.
Do not treat deterministic repeats of an identical greedy request as
independent samples. Keep raw grades and never execute proposed calls.
