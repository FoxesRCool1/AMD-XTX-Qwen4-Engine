# H20e · Follow-ups in the restricted release

17 December 2026 · [H00 integration](followup.md) · [Full H20e scope](../../../todo/2026-12-16-h20.md#h20e--follow-up-steps-have-no-failure-branch-and-no-git-actions)

**Restricted checks passed on the default CLI.** Live input still requires an explicit opt-in. The default agent has no tool to commit, merge or push. The optional Git demo runs separately in disposable repositories.

## What the CLI accepts

* A live step is a user instruction. APPEND depends on successful completion of the active step. QUEUE is independent. A failed, cancelled or uncertain prerequisite blocks its dependents.
* The [input checks](../../../crates/agent/src/live/followup.rs) cover APPEND, QUEUE, STEER, rule-routed work and insertion with `/before`. Recognized requests for automatic Git actions, publication, conditional execution or automatic repair are refused before saving. Recognized requests to rerun tests require `--check`. Asking for an explanation of `git push` is allowed.
* [Resume](../../../crates/agent/src/live/plan/resume.rs) checks the selected instruction and current permissions before reserving it. Unknown plan or step fields and non-null demo operations or object IDs prevent resume. The saved plan remains inspectable. Format 7 is unchanged.
* Language rules cover common German and English phrases and can miss or misclassify free text. They confer no permissions. Automatic steps and applied live corrections cannot reuse existing grants for external tools, including read-only extensions. The [runtime](../../../crates/agent/src/runtime/group.rs) blocks direct MCP and remote tool calls. The [router](../../../crates/agent/src/route/gate.rs) checks the resolved target, including handles. Local tools still require their usual permissions.
* When a step produces new check evidence, [completion](../../../crates/agent/src/live.rs) requires the latest check to be valid, current and passing. An optimistic model answer cannot substitute for that evidence. A plain conversational step does not require a test run.

## Evidence

All tests used the [default release binary](../../../bench/results/H00-20261216/h20e-restricted/binaries.sha256) and scripted loopback responses where a model was needed. No GPU was used. The previous binary matches the [T24 baseline](../../../bench/results/H00-20261216/t24-restricted/binaries.sha256).

| Control | Observed |
|---|---|
| [Event stream](../../../tools/harness/test_h20_followup.py) | 19 rejected inputs left the saved plan and model request count unchanged. The permitted explanation ran once. |
| [Observed PTY](../../../bench/results/H00-20261216/h20e-restricted/pty.jsonl) | Ten refusals while Main was held. Only file enumeration and branch lookup ran. The observer checked exact Git arguments, files, index, stash, config, local and remote refs and the remote hook log. |
| E41 controls in the same PTY harness | Missing Bubblewrap started zero tests. Tool deadline and user STOP each interrupted one sandboxed test. All three blocked the dependent append. No repair, Git mutation or external connection occurred. |
| Restart | The previous binary saved a conditional repair and a push with Git options. Both were refused on resume without a plan change. The independent explanation ran once. A separate restart without `--check` refused a saved rerun. |
| Tool permissions | A preapproved MCP call on APPEND, QUEUE and STEER reached no tool start. A routed catalog call was denied before execution. |
| Check evidence | Empty discovery with exit code zero and a failed test both blocked the append. A passing test released it once. |
| [M49](../../../bench/results/H00-20261216/h20e-restricted/m49.jsonl) | The check survived a model switch and expired on HEAD change. Both push requests failed. |

The [Rust suite](../../../bench/results/H00-20261216/h20e-restricted/agent.log) passed 150 tests with two unrelated ignores. The [21 H20 tests](../../../bench/results/H00-20261216/h20e-restricted/feedback.log), [ten process checks](../../../bench/results/H00-20261216/h20e-restricted/live.jsonl), [seven MA08 tests](../../../bench/results/H00-20261216/h20e-restricted/ma08.log) and [eight switch controls](../../../bench/results/H00-20261216/h20e-restricted/switch.jsonl) passed. The [HTTP-only CI variant](../../../bench/results/H00-20261216/h20e-restricted/http.log) skipped the local sandbox case.

## Remaining scope

H20e parts 2–5 remain open. There are no typed failure branches, bounded repair steps or approved production Git operations. The E41 controls establish safe refusal only. The demo results for E37–E56 do not count as default-build acceptance. Refusal timings do not measure durable save latency. Full H20 performance and release approval remain separate.

## Repeat locally

Use Linux with Bubblewrap, user namespaces, process tracing and loopback available. Run from the repository root. Add `--previous PATH` to the PTY command to include the cross-version test with the previous T24 binary.

```sh
cargo build --offline --locked --release -p cli
cargo test --offline --locked --release -p agent --lib
python3 -B -m unittest discover -s tools/harness -p 'test_h20*.py' -v
python3 -B tools/harness/h20e_release.py target/release/crimson
python3 -B tools/harness/h00_live_safety.py target/release/crimson
python3 -B tools/harness/h00_25_verify.py target/release/crimson
python3 -B tools/harness/h00_27_git.py target/release/crimson
```
