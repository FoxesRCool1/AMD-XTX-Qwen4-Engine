//! An explicit stop can be lifted for one unstarted queue entry. The
//! old pending inputs remain inspectable but never roll into that turn.
use super::*;

impl Journal {
    pub(super) fn resume(
        db: &Store,
        state: &session::State,
        conn: Connection,
        args: &str,
    ) -> Result<Self> {
        let (job, step) = args.trim().split_once(' ').context("expected JOB STEP")?;
        let job: i64 = job.parse()?;
        let step: usize = step.trim().parse()?;
        ensure!(state.pending.is_none(), "unresolved tool effect");
        let body: String = conn
            .query_row(
                "SELECT body FROM live_plan JOIN live_jobs ON live_jobs.id=live_plan.job
             WHERE branch=? AND job=? ORDER BY revision DESC LIMIT 1",
                params![db.branch, job],
                |r| r.get(0),
            )
            .context("unknown job on this branch")?;
        let plan: Plan = serde_json::from_str(&body)?;
        ensure!(plan.valid() && plan.stopped, "expected a stopped job");
        ensure!(
            plan.steps
                .iter()
                .all(|s| !matches!(s.phase, Phase::Started | Phase::Unknown | Phase::Applied)),
            "unresolved outcome, inspect the plan"
        );
        ensure!(
            plan.steps.iter().filter_map(|s| s.result).max() == Some(db.head),
            "branch moved since stop"
        );
        let target = plan.steps.get(step).context("no such step")?;
        ensure!(
            target.intent == Intent::Queue && !target.instruction.is_empty(),
            "select a pending queue entry"
        );
        let journal = Self {
            job,
            db: conn,
            branch: db.branch.clone(),
            session: db.id.clone(),
            floor: plan.steps.len(),
            active: std::cell::Cell::new(step),
            plan: RefCell::new(plan),
            snapshot: Default::default(),
            pins: RefCell::new(state.pin_copy()),
            #[cfg(feature = "h20-demo")]
            demo: None,
        };
        journal.write(|p| {
            p.stopped = false;
            p.reserve(step)
        })?;
        Ok(journal)
    }
}
