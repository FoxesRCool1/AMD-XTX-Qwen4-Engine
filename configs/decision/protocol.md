# Frozen decision experiment v1

The endpoint is Qwen4 UD-IQ4_XS on the designated single XTX. The decision is per assignment. Every model call uses the same fixed arm and seed. The first 16-round development smoke is excluded. Its saturation triggered a new 32-round pilot with a shorter tool-use instruction. The original task selection, 11/29 seeds, and randomized within-block order are unchanged. Registry downloads gate availability. Resume unready jobs in saved order, never replace a failed task with a different one. Controls use the official development patch only in a fresh grader container. An unchanged pass or reference failure blocks the environment. Allow one diagnostic retry of a broken environment, keeping both records. Never rerun an unsuccessful agent for a better result. Regrade a missing technical result using the existing immutable diff only.

The primary comparison uses high. Every arm has the same 180 s and 8,192 generated tokens including reasoning, 4,096 per call and 32 tool rounds. The secondary analysis counts exact total tokens, fresh prefill separately and time to success capped at the horizon. Success requires a submitted nonempty patch, upstream resolution and a completed answer. Raw upstream resolution is reported separately. Use the same rule for model fitting. Label incomplete generation, invalid calls and timeouts as unsuccessful. No training on private data, on validation labels, or on later operations as features. Train/validation units are repositories. An arm without a given seed is missing. Simulate only paired task-seeds with all arms present. The measured high template is the default proxy for this template revision. Use the high fallback for coding tasks with no status shortcut. The random arm uses a uniform mixture, seed 407. The post-hoc best arm is an upper bound.

Use one global risk group for eligible English coding tasks. No downgrades on explicit instructions, unclear language, incomplete telemetry or missing evidence. Require at least five independent groups, an adequate sample estimated from discordance, a 95% paired lower bound above -0.02 and at least 10% lower capped solution time. A quality gain requires a lower bound above zero. Resample whole repositories 10,000 times with seed 407. Show raw counts and leave-one-group-out sensitivity. Identical results and few repositories remain inconclusive. The pilot alone cannot authorize production changes. Do not select or release on Brier loss or latency alone. The three MLP seeds are 11, 29 and 47. For R5 map no/brief/deep thinking and weak/tie/strong by argmax to off/low/high, with no tuning. Report R5 as indirect proxies.

Require normalized or zero vectors, Rust/Python score and normalized cost absolute error at most 1e-5, encoder absolute error at most 1e-5 and cosine at least 0.99999 for nonzero vectors. Require one-worker p95 at most 10 ms and additional peak RSS at most 200 MiB at 64 tokens, 100 warmups and 1,000 calls after loading. Require exact deterministic output and unchanged warm reuse before timing comparisons. Follow bench/PROTOCOL.md for a repeat of any apparent slowdown. A failed gate keeps the default.

## Supplemental budget check

Declared after the three-arm results and 28 xhigh observations. Measure the effect of the suggested larger budget on the two original smoke training tasks only. Run off, low, high and xhigh with seed 11 once each. Keep tools, instruction, 32 rounds and environment unchanged. Allow 900 seconds, 32,768 generated tokens and 8,192 per call. Extend the disposable container lifetime to cover this horizon. This is exploratory. Never mix outcomes with the pilot, select a release threshold on this check or change a validation run.

## Additional training seed

For the three-arm harness follow-up, take the first task in frozen pilot
order from each training repository. Use generation seed 47 for off, low
and high with the original budget, fixed server build, images and grading
controls. Shuffle repository blocks and arm order with RNG seed 407.
Freeze this list before collection. Keep every failure. Require a valid
grade for every new job before merging. Leave the pilot and both held-out
splits unchanged. Average seeds within each task and action as in the
pilot. A third measurement on a task does not add an independent task or
repository. Use these results for diagnostic fits only.
