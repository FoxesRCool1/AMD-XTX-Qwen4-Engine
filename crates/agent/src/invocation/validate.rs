//! Validate native invocation options before opening a session.
use super::*;

pub(super) fn validate(command: &str, opts: &Options, target: &Target<'_>) -> Result<()> {
    let kind = target.kind;
    ensure!(
        kind == "http" || target.adapter.is_none(),
        "--adapter requires --backend http"
    );
    let native = &target.native;
    ensure!(
        opts.tokens > 0
            && opts.per_call > 0
            && opts.per_call <= budget::MAX_OUTPUT
            && (1..=86400).contains(&opts.seconds)
            && opts.rounds <= 1024,
        "invalid budget"
    );
    ensure!(
        native.is_empty() || kind == "native",
        "pass engine options to the HTTP server"
    );
    ensure!(
        (opts.experiments.checkpoint_min == 0 && opts.experiments.checkpoint_replay_ms.is_none())
            || opts.experiments.checkpoint,
        "checkpoint write policy requires --checkpoint"
    );
    ensure!(
        !opts.experiments.checkpoint
            || (kind == "native"
                && !opts.policy.remote
                && matches!(command, "run" | "chat" | "resume")),
        "--checkpoint needs local native run, chat or resume"
    );
    ensure!(
        !opts.policy.remote || opts.attachments.is_empty(),
        "no task attachments"
    );
    ensure!(
        opts.attachments.is_empty() || matches!(command, "run" | "chat" | "resume"),
        "--attach needs run, chat or resume"
    );
    Ok(())
}
