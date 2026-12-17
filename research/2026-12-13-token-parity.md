# LQ2 · Qwen4 input parity

**2026-12-17 follow-up.** The [native input path](../docs/server.md#native-qwen4-tokenization)
now matches all 538 native cases and four derived continuations. The [Harness](../docs/cli-backend-contract.md)
selects it on supporting engine adapters. The original measurements below still describe
the default for direct HTTP requests. See [the replay instructions](#replaying-the-fix).

**Decision.** Continue the long-context investigation with LQ3 on the unchanged LQ1 inputs. The 450 previously scored requests, including every miss, reached the worker with exactly the native Qwen4 token IDs. They span 26,163,131 input tokens. A separate issue affects coding conversations. All three recorded Qwen Code requests produced identical rendered bytes but different token sequences. Preserve message-part boundaries in any input fix, even for text without special markers.

[Reproduction and frozen cases](../bench/results/lq2-xtx-20261213/README.md) · [LQ1 results](2026-12-12-long-context-quality.md) · [Roadmap](../todo/2026-12-12-long-context-quality.md)

## Two complete passes

The host test sends requests through the real HTTP router, reads the prompt from `/apply-template` and captures the integer vector delivered by `/v1/chat/completions` to a scripted worker. Each case runs with tokenizer caching bypassed, enabled and enabled again. No model decoding, GPU allocation or tool execution takes place. Two independent processes produced byte-identical input, reference and worker files. Each pass covered 542 requests and 1,626 job submissions.

| Input family | Requests | Same rendered bytes | Same worker IDs | Same Rust tokenizer given reference segments |
|---|---:|---:|---:|---:|
| LQ1 development 25K–128K | 200 | 200 | 200 | 200 |
| LQ1 compact | 200 | 200 | 200 | 200 |
| LQ1 tiered 256K inputs | 50 | 50 | 50 | 50 |
| Recorded Qwen Code requests | 3 | 3 | 0 | 3 |
| Targeted native probes | 85 | 80 | 23 | 85 |
| Assistant continuation, derived expectation | 4 | 4 | 2 | 4 |

The first five rows use the native encoder. The last row extends an open assistant turn with partial content or reasoning. Qwen's encoder does not expose the server's continuation API. Of the 538 native comparisons, 65 differ in IDs. Five of these already differ in rendered bytes. The probes deliberately concentrate failures, so none of these ratios estimates user traffic or answer accuracy. The 200 reserved LQ1 requests remain untouched.

## What changes in coding conversations

| Recorded input | Worker tokens | Native tokens | First differing index | Merges across boundaries |
|---|---:|---:|---:|---|
| [Tool call](../bench/workloads/qwen-toolcall.json) | 10,542 | 10,545 | 9,914 | Three adjacent user parts |
| [Patch](../bench/workloads/qwen-patch.json) | 12,557 | 12,561 | 9,914 | Same three plus one tool result |
| [Memory](../bench/workloads/qwen-memory.json) | 8,413 | 8,414 | 7,311 | One tool result |

All eight edits are explained by two merges. At a user-part boundary, `>` and `<` become ID 1721 together instead of 29 then 27. At a tool boundary, two newlines become 271 instead of 198 then 198. The patch turn shares a prefix with the tool-call turn, so three edits recur. Each case has a complete list of zero-based offsets in [cases.jsonl](../bench/results/lq2-xtx-20261213/cases.jsonl). Changing special-token handling alone would leave these merges in place.

## Why the IDs differ

[Qwen's encoder](https://huggingface.co/Qwen/Qwen4-35B-A3B/blob/c93e56b88723044caa5fb44d752795e41f7a0cc8/encoding_qwen4.py) marks which segments permit special tokens. The [tokenizer](https://huggingface.co/Qwen/Qwen4-35B-A3B/blob/c93e56b88723044caa5fb44d752795e41f7a0cc8/tokenization_qwen4.py) applies BPE separately to each segment. The [server](../crates/server/src/api/prepare.rs) renders a string first. Its [span cache](../crates/server/src/api/prompt_tokens.rs) preserves the whole-string encoding, which recognizes controls throughout.

* **Literal controls.** All 33 named special tokens used as ordinary user text changed IDs. In the [published example](https://huggingface.co/Qwen/Qwen4-35B-A3B/blob/c93e56b88723044caa5fb44d752795e41f7a0cc8/README-tokenizer.md) the server sends 35 tokens and Qwen sends 36. At index 27, the server uses 220 and 248068 for a space followed by a literal think tag. Qwen uses 361, 26003 and 29. The real generation tag still has ID 248068. Both partial replies containing literal controls also differed.
* **Boundaries.** A single `hello` and the parts `hel` plus `lo` have identical rendered text. The server sends 14556 for both short forms. Native Qwen sends 47473 and 379 for the split form. This recurs with a 1,100-token prefix and three reused spans. The discrepancy also occurs with caching disabled. Three of six whitespace probes differ, as do all nine literal tags placed at offsets −1, 0 and +1 around 512, 1024 and 2048. All four reasoning effort settings agree. The multilingual, combining-mark, NUL and mixed-digit controls agree.
* **Tool order.** The server [normalizes schema keys](../crates/template/src/lib.rs) to llama-server order. Qwen retains the supplied order for complete function schemas. Sorting the input keys changed the native rendered bytes in all five pairs. With server order the five renders agree, including reversed results with explicit IDs. The two cases with literal markers in arguments or results still differ in tokens.
* **Controls on the diagnosis.** With normalized inputs, substituting the pinned compatibility Jinja for the embedded source gave the same bytes in 538/538 cases. Flattening the official segments and enabling special tokens everywhere reproduced the worker vector in every byte-equal case. Feeding the official segments and their individual flags to the existing Rust tokenizer reproduced the reference vectors in every case. This last test supplies the correct segmentation externally. A serving implementation still has to construct it.

## Cache and n-gram checks

Cache bypass, first enabled pass and repeat agreed on all 542 worker vectors. The repeat saw 1,388 tokenizer-span hits over 456 requests. The other requests had no repeat hits. The host [PLE row function](../crates/model/src/ple.rs) matched the contiguous lookup at 178,234 position/width pairs for the first two positions after each cut, carrying both predecessors. Resetting that history changed at least one of the sixteen row indices at every checked position. This is a sensitivity control on the host. GPU state restoration, speculative rollback and the K/V cache remain LQ5 work.

## Recommendation

Keep the LQ1 baseline and existing parser intact. Separately prototype an opt-in input path that carries ordered text spans and special-token permissions through rendering. A cache entry needs the cut positions and permissions as well as the bytes. Recovering boundaries from the final string is ambiguous. Keep the existing tool-order contract explicit. Validate genuine image cells separately from literal placeholders. Before changing defaults, replay the three coding conversations, measure task outcomes, prefill and first-token latency on the XTX, and verify warm and uncached parity. The audit leaves production code untouched. It measures neither answer quality nor throughput.

## Replaying the fix

Use the [frozen inputs and verified reference](../bench/results/lq2-xtx-20261213/README.md)
with a new output directory for each run. Keep `AMD_ENGINE_MODEL` set to the first shard.

```sh
python3 -IB tools/lq2.py "$ref" target/lq2-native --native
python3 -IB tools/lq2.py "$ref" target/lq2-compat --check
cargo test --release --locked -p agent --features native counted_cached_and_dispatched_prompts_agree
```

The native replay checks the segment ends and permissions from `/apply-template`
against the pinned encoder. It compares both forms of `/tokenize` with the worker
vector, then checks dispatch with cache bypassed, enabled and warm. Two native
captures produced identical worker files. All 450 LQ1 prompts, 85 targeted probes,
three recorded Qwen Code prompts and four continuations matched. The compatibility
capture reproduced the frozen worker hash. The Harness test also checks the
reported prompt usage and binding across turns with a scripted worker.
These CPU checks do not measure coding quality or GPU performance.
