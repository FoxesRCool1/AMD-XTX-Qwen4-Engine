//! An explicit stop can be lifted for one unstarted queue entry. The
//! old pending inputs remain inspectable but never roll into that turn.
use super::*;

impl Journal {
    pub fn latest(db: &Store, job: Option<i64>) -> Result<Value> {
        let conn = Connection::open(db.obj.0.parent().unwrap().join("history.sqlite"))?;
        let (id, rev, body): (i64,i64, String) = conn
            .query_row(
                "SELECT job,revision,body FROM live_plan JOIN live_jobs ON live_jobs.id=live_plan.job
             WHERE branch=? AND (? IS NULL OR job=?) ORDER BY job DESC,revision DESC LIMIT 1",
                params![db.branch, job, job],
                |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
            )
            .context("no live plan on this branch")?;
        let plan: Plan = serde_json::from_str(&body)?;
        if session::schema::version(&conn)? >= 7 {
            session::portable::verify_plan(&conn, id, u64::try_from(rev)?, &body)?;
        }
        let report = json!({"job":id,"plan":plan,"recovery":"Inspect started actions before retry. No automatic replay."});
        #[cfg(feature = "h20-demo")]
        let report = demo::observe(report, &plan);
        Ok(report)
    }

    pub(super) fn resume(
        db: &Store,
        state: &session::State,
        conn: Connection,
        args: &str,
        has_check: bool,
    ) -> Result<Self> {
        let (job, step) = args.trim().split_once(' ').context("expected JOB STEP")?;
        let job: i64 = job.parse()?;
        let step: usize = step.trim().parse()?;
        ensure!(state.pending.is_none(), "unresolved tool effect");
        let (revision, body): (i64, String) = conn
            .query_row(
                "SELECT revision,body FROM live_plan JOIN live_jobs ON live_jobs.id=live_plan.job
             WHERE branch=? AND job=? ORDER BY revision DESC LIMIT 1",
                params![db.branch, job],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .context("unknown job on this branch")?;
        let plan: Plan = serde_json::from_str(&body)?;
        session::portable::verify_plan(&conn, job, u64::try_from(revision)?, &body)?;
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
        // Optional builds and future plan formats may attach operations
        // that this reader would otherwise silently reduce to free text.
        plain_queue(&body)?;
        followup::check(&target.instruction, true, has_check)?;
        let journal = Self {
            job,
            db: conn,
            branch: db.branch.clone(),
            session: db.id.clone(),
            floor: plan.steps.len(),
            has_check,
            active: std::cell::Cell::new(step),
            plan: RefCell::new(plan),
            switch: Default::default(),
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

// Format 7 authenticates the raw body, including optional fields. Do not
// rewrite a stopped graph whose semantics we cannot preserve on resume.
fn plain_queue(body: &str) -> Result<()> {
    let raw = wire::parse(body.as_bytes())?;
    let known = |value: &Value, fields: &[&str]| {
        value
            .as_object()
            .is_some_and(|obj| obj.keys().all(|key| fields.contains(&key.as_str())))
    };
    ensure!(
        known(&raw, &["revision", "stopped", "steps", "seen"])
            && raw["steps"]
                .as_array()
                .is_some_and(|steps| steps.iter().all(|step| known(
                    step,
                    &[
                        "message",
                        "intent",
                        "instruction",
                        "phase",
                        "after",
                        "result",
                        "operation",
                        "oid"
                    ]
                ) && step["operation"].is_null()
                    && step["oid"].is_null())),
        "unsupported live plan operation or condition, resume refused"
    );
    Ok(())
}

#[test]
fn unknown_operations_never_become_text_on_resume() {
    let mut raw =
        json!({"steps":[{"instruction":"Explain the change","operation":null,"oid":null}]});
    assert!(plain_queue(&raw.to_string()).is_ok());
    for (field, value) in [
        ("operation", json!("Push")),
        ("oid", json!("abc")),
        ("when", json!("failed")),
    ] {
        let mut candidate = raw.clone();
        candidate["steps"][0][field] = value;
        assert!(plain_queue(&candidate.to_string()).is_err());
    }
    raw["version"] = json!(2);
    assert!(plain_queue(&raw.to_string()).is_err());
}
