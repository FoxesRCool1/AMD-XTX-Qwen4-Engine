use super::*;

#[test]
fn ordinary_invocations_keep_experiments_and_grants_off() -> Result<()> {
    for command in ["chat", "run", "resume", "doctor"] {
        let args = [command.to_string()];
        let invocation = parse(&args)?;
        let action = invocation.action;
        let opts = invocation.opts;
        let policy = &opts.policy;
        let experiments = &opts.experiments;
        assert_eq!(invocation.target.kind, "http");
        assert_eq!(invocation.target.port, 8090);
        assert!(invocation.target.adapter.is_none());
        assert!(action.render == backend::Render::Adapter);
        assert!(!action.calibrate && !action.probe_json && !invocation.direct);
        assert!(!policy.edit && !policy.trust && !policy.remote && !policy.control_tools);
        assert!(!policy.edit_handles && !policy.repo_tools && policy.check.is_none());
        assert!(policy.loaded.is_empty() && policy.role.is_none() && policy.pair_group.is_none());
        assert!(!route::Shared::open(&invocation.setup, policy)?.on());
        assert!(!experiments.checkpoint && !experiments.overlap);
        assert!(!experiments.draft_context && !experiments.draft_prefill);
        #[cfg(feature = "blink")]
        assert!(experiments.shadow.is_none());
        assert!(!opts.close_turns && !opts.stable_tool_results && !opts.reference);
        assert!(opts.stream && !opts.diagnostics && opts.effort.is_none());
    }
    Ok(())
}

#[test]
fn mutating_maintenance_and_switching_require_explicit_apply() -> Result<()> {
    for command in [vec!["gc"], vec!["migrate"], vec!["model-switch", "8091"]] {
        let mut args: Vec<_> = command.into_iter().map(String::from).collect();
        assert!(!parse(&args)?.action.collect);
        args.push("--apply".into());
        assert!(parse(&args)?.action.collect);
        args.push("--dry-run".into());
        assert!(parse(&args).is_err());
    }
    Ok(())
}

#[test]
fn long_native_checkpoint_flags_reach_the_worker() -> Result<()> {
    let args = [
        "chat",
        "--backend",
        "native",
        "--checkpoint",
        "--checkpoint-read-only",
        "--ctx",
        "524288",
        "--experimental-context",
        "--kv",
        "q8",
        "--seqs",
        "1",
    ]
    .map(String::from);
    let invocation = parse(&args)?;
    assert_eq!(invocation.opts.experiments.checkpoint_min, usize::MAX);
    assert!(
        invocation
            .target
            .native
            .contains(&"--experimental-context".into())
    );
    assert!(parse(&["chat".into(), "--checkpoint-read-only".into()]).is_err());
    Ok(())
}

#[test]
fn native_million_context_forwards_confirmation_and_ring() -> Result<()> {
    let args = [
        "chat",
        "--backend",
        "native",
        "--ctx",
        "1048576",
        "--experimental-context",
        "--confirm-context",
        "1048576",
        "--kv-hot",
        "65536",
    ]
    .map(String::from);
    let native = parse(&args)?.target.native;
    assert!(
        native
            .windows(2)
            .any(|p| p == ["--confirm-context", "1048576"])
    );
    assert!(native.windows(2).any(|p| p == ["--kv-hot", "65536"]));
    assert!(parse(&args[..args.len() - 1]).is_err());
    Ok(())
}
