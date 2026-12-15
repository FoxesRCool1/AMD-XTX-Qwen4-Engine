# CLI integration handoff

The terminal is opt-in on `harness`. The CLI integration preserves H16–H19 repository tools, turn recovery, shared session objects, cached template tokenization, check staging and round timing. See the [verification report](cli-tui-report.md) for what was tested on each build.

## Ownership and open contracts

| Owner | Current CLI behavior | Needed before enabling more controls |
| --- | --- | --- |
| Harness and worker API | Session plans cap the next request and can confirm template rendering. Readback is absent on the baseline worker. | Agree on the [optional preview contract](cli-backend-contract.md) or an equivalent capability, including allowed ranges, source, effect time and immutable worker identity. Test missing fields, stale plans, rollback and the effective follow-up request. |
| Harness | F3 reads the prompt estimate, last actual total, reserve, available prefix counts, summaries and saved revisions. Manual compaction delegates to the existing job. | Provide a versioned prompt breakdown with disjoint categories, template overhead, pinned instructions, attachments and archive costs. Expose a safe preview for compaction when available. |
| Harness scheduler | F4 uses role events and final workflow evidence. Slots are configured capacity. One slot implies serial generation. Ctrl+C requests stop. | Supply workflow-scoped lifecycle events, blockers, assignments, processes, occupancy, current checks and conflict state. Pause, takeover, reassignment, safe-point correction, lower-budget review and automatic routing need scheduler support and acknowledgement. |
| Resource Integrity and worker | F5 shows startup settings and capability limits. The CLI delegates existing private native sleep and resume. Model discovery is read-only. | Expose supported model identities, verified alternatives, admission cost, memory consequences, reload and rollback capabilities. Keep GPU allocation, model lifetime, checkpoints and cache invalidation with their owners. |
| Worker telemetry | F7 separates measured decode, prefill, end-to-end, speculative rounds and acceptance. Hardware readings are unavailable. | Provide timestamped per-worker or per-slot samples with units, sampling window, device identity and supported fields. Distinguish reserved from used bytes and device totals from process values. Energy efficiency requires a measured energy interval. |
| Decision Model | The CLI displays the worker's reported mode. Profiles are editable targets. Auto delegation requires an explicit request. | Expose the backend's supported modes, routing decision and constraints. The terminal must never choose a substitute model or simulate a decision. |

## Shared files

The independent UI lives under `crates/agent/src/ui.rs` and `ui/`. CLI adapters include `chat.rs`, `chat_actions.rs`, `control/`, `events.rs`, `replay.rs`, `skills.rs`, `mcp/` and `session/interactive.rs`. The following files also handle noninteractive commands.

- `lib.rs`, `help.txt`, `backend.rs` and `wire.rs` wire flags, mode selection, discovery, replay and public text into the existing agent.
- `runtime.rs`, `runtime/{request,closing,group}.rs`, `context.rs`, `experiments/draft.rs` and `history.rs` pass request options and skill context, report tool and usage events and delegate fitting and history to the Harness.
- `tools.rs`, `media.rs`, `session.rs` and `session/evidence.rs` connect optional tools, attachment inspection, interactive history and evidence classification.
- Preserve the complete-read check in `tools/edits.rs` and the matching read-cache key in `tools.rs`. The model sees short handles. `session/collection.rs` traces full object IDs and recognizes legacy omission markers.
- Keep the shared library mounts from `check.rs` in the check, document and MCP sandboxes. Confirm cancellation still distinguishes an interrupted local check from an unknown external effect.
- Review dependency and CI edits separately. Keep the CPU checks independent of native worker availability.

The server preview experiment and scheduler instrumentation were removed in `40e5766`. The CLI integration leaves the server, engine, GPU, decision code and Swarm scheduler unchanged.

## Verification during parallel development

Run from the CLI worktree with an offline Cargo cache. The PTY tests create temporary projects. Interactive and extension probes use their own ephemeral loopback fixtures. No inference server or device is required.

```bash
cargo build --offline --locked --release -p cli
cargo test --offline --locked --release -p agent -p cli
python3 -B tools/cli/controls.py
python3 -B tools/cli/terminal.py
python3 -B tools/cli/dashboards.py
python3 -B tools/cli/interactive.py
python3 -B tools/cli/regressions.py
python3 -B tools/cli/extensions.py
python3 -B tools/cli/tmux_check.py
python3 -B tools/cli/measure.py --idle 0
python3 -B -m unittest discover -s tools/harness
cargo build --offline --locked --release -p cli --features cli/blink
python3 -B -m unittest tools.harness.test_cli.TestAgent.test_shadow_controls_and_explicit_fallback
```

The stdio extension case requires Bubblewrap and user namespaces. The tmux case uses a private socket and accepts `TMUX_BIN`. Keep the [earlier measurements](cli-tui-report.md) separate from current CPU replay evidence.

## Integration gates

1. Reconcile the agent adapters with the owner branches. Exercise malformed events, cancellation, stale confirmations, concurrent status, recovery, tool approvals and output parity against their current contracts.
2. Check terminal-specific Ctrl+5, successful editor handoff and real display behavior. Track partial CLI features including rich Markdown, clipboard support, attachment previews and complete extension lifecycle reporting.
3. Reserve exclusive GPU checks for integration. Follow the repository protocols and compare with the local XTX baseline. Verify output parity and repeat noisy trials before making performance claims. Earlier R9700 results apply only to their recorded revisions.
4. Keep line chat as the default until the release gates in the verification report pass.
