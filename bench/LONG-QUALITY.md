# LQ1 long-context quality benchmark

This is an occasional diagnostic for [the long-context roadmap](../todo/2026-12-12-long-context-quality.md). Keep the existing NR needle runs and the performance protocol separate. Use Python 3.11 or newer from the checkout root. The live commands contact only the loopback server. They neither launch it nor change the serving configuration.

## What one score means

The development split has 200 questions on four archives. Two are near 25,000 tokens, one near 80,000 and one near 128,000. Each contains 50 questions' worth of independent project records scattered through the repository's existing [source workload](workloads/README.md). Every request supplies one question after its archive. Evidence, expected values and labels stay outside the request except for the source records themselves. Code is text and is never executed.

| Kind | Cases per archive | Expected set |
|---|---:|---|
| single | 10 | One exact string constant |
| absent | 10 | No definition for the requested identifier, despite a similarly named one |
| multi | 5 | All three node IDs for the named set |
| distractor | 5 | Exact name among three similar identifiers |
| version | 5 | Release ID at the highest revision, regardless of record order |
| semantic | 5 | Code for an event described by a paraphrase |
| hop | 5 | Follow an alias to a function and retrieve its return value |
| caller | 5 | Three direct callers, excluding a declaration, comment and indirect caller |

Exact success requires a normal stop, no tool calls, and one JSON array of unique strings with precisely the correct values in any order. Whitespace is immaterial. A missing record requires the explicit empty array. A refusal, invalid JSON, duplicate, non-string item, or length cutoff fails. The grader sees the delivered content after server JSON cleanup. Invalid outputs receive zero hits and no emitted items in the set metrics. Report their count separately. Precision is hits divided by hits plus extras. Recall is hits divided by expected values. An extra may be a real but irrelevant identifier. A syntactically valid wrong answer is still wrong.

The **compact** control keeps every project's records and distractors in the same relative order and removes unrelated filler. Its case IDs designate the matching development questions. Only the recorded token counts describe the actual short prompts. **Tiered** contains 50 separate cases near 256,000 tokens. **Holdout** has 200 separate prompts using new seeds and disjoint semantic topics. Freeze it without inference. Run it only once the candidate and decision criteria are fixed. The same task templates and library source are shared across splits.

## Freeze before inference

Use the repository's GPU checks and an isolated AMD-Engine endpoint. Set the fixed Qwen4 model, Q8 K/V, two draft tokens, one sequence, 2,048-token prefill chunks and F16 prefill. The measured server is the tool-call release [896c25b](https://github.com/Maggus407/AMD-Engine/commit/896c25bc56f60790ddb4292acdf0c4c833b59961). No changes to the engine are required. Server context must fit the rendered prompt and 96 output tokens. Use 131072 for development, 65536 for the compact control, and 262144 with `--kv-hot 65536` for the tiered run.

```sh
python3 -I tools/test_long_quality.py
dir=target/lq1
mkdir -p "$dir"
for split in dev compact tiered holdout; do
    python3 -I tools/long_quality.py --port 18176 freeze \
        --split "$split" --manifest "$dir/$split.json"
done
```

Freezing uses only `/apply-template` and `/tokenize`. It selects the source line count, then records SHA-256 for the input file, canonical request, rendered UTF-8 prompt and token IDs packed as unsigned 32-bit little-endian words. Token spans are zero-based, end-exclusive indices into the rendered prompt. Byte pieces are checked against the rendered text. The IDs are reconstructed through the tokenizer API. Inference also checks the actual prompt count. A worker-side ID trace for native template parity belongs to LQ2.

Keep the manifests and their printed digests with the study. Use the same frozen files for candidates. Never silently regenerate after a mismatch. A modified question, sampler, template, tokenizer or corpus needs a separate experiment. In the private checkout the measurements in `bench/results/lq1-xtx-20261212/` include all four manifests. The example uses the measured development digest.

## Run and compare

Use a fresh server for each run. Supply a build identifier or executable digest as the label. Warm-up, all prompt checks and grading are automatic. A file named `STOP` in the output directory stops the runner before the next measured request. Output files are created exclusively.

```sh
digest=4d0428ca0e608e062472d47fccdb3218ad8b0cf6cd171060a0e67a69cfb70321
python3 -I tools/long_quality.py --port 18176 run --manifest "$dir/dev.json" \
    --sha256 "$digest" --label 896c25b-q8-f16 --out "$dir/first.jsonl"
# Restart the server, repeat with second.jsonl, then audit offline.
python3 -I tools/lq_report.py "$dir/dev.json" "$dir/first.jsonl" "$dir/second.jsonl"
```

A run checks all fingerprints before the discarded warm-up. It uses greedy decoding, seed 1, thinking off, `response_format=json_object` and prompt reuse. It records server metadata first, then 50 cases and one extra immediate repeat per archive. Repeats are excluded from accuracy. Check the first prompt's actual cache count before calling it cold. The other questions reuse a common archive. The first-token and full response timings exclude fingerprint preparation. Short answers make this an unsuitable decode-throughput test.

Use `--compact "$dir/compact.json" "$dir/compact.jsonl"` on the development report to compare the same tasks under different inputs. Ordinary run comparisons reject manifest drift, incomplete or reordered data, ID mismatches and stale grades. Repeats measure stability. They do not increase the number of independent questions. Archive-level effects and shared templates limit statistical interpretation. The small per-size samples cannot certify 95–98% reliability.
