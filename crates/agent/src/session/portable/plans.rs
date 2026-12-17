//! Keep the actual instructions in live_plan. The typed dependency projection
//! authenticates the complete revision, including fields of optional builds.
use super::*;

fn projection(db: &Connection, job: i64, revision: u64, raw: &str) -> Result<(String, String)> {
    let (branch, head): (String, i64) =
        db.query_row("select branch,head from live_jobs where id=?", [job], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    let plan: live::Plan = serde_json::from_str(raw)?;
    ensure!(
        plan.revision == revision
            && !plan.steps.is_empty()
            && plan.steps.len() <= 256
            && plan.valid(),
        "invalid task graph"
    );
    let mut ids = std::collections::BTreeSet::new();
    let mut steps = vec![];
    for (id, step) in plan.steps.iter().enumerate() {
        ensure!(
            ids.insert(step.message) && plan.seen.contains(&step.message),
            "invalid plan message"
        );
        if let Some(result) = step.result {
            ensure!(
                db.query_row(
                    "select exists(select 1 from events where seq=?)",
                    [result],
                    |r| r.get::<_, bool>(0)
                )?,
                "missing plan result"
            );
        }
        steps.push(json!({"id":id,"after":step.after,"message":step.message,"result":step.result,"phase":step.phase}));
    }
    let body = json!({"version":1,"type":"task_dependency","job":job,"revision":revision,
        "head":head,"stopped":plan.stopped,"steps":steps})
    .to_string();
    let digest = hash(serde_json::to_vec(&(branch, raw, &body))?);
    Ok((body, digest))
}

pub(crate) fn record_plan(db: &Connection, job: i64, revision: u64, raw: &str) -> Result<()> {
    let (body, digest) = projection(db, job, revision, raw)?;
    db.execute(
        "insert into journal_plans values(?,?,?,?)",
        params![job, i64::try_from(revision)?, body, digest],
    )?;
    Ok(())
}

pub(crate) fn verify_plan(db: &Connection, job: i64, revision: u64, raw: &str) -> Result<()> {
    let expected = projection(db, job, revision, raw)?;
    let stored = db.query_row(
        "select body,digest from journal_plans where job=? and revision=?",
        params![job, i64::try_from(revision)?],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    ensure!(stored == expected, "plan checksum mismatch");
    Ok(())
}

pub(super) fn scan(db: &Connection, version: i64, write: bool) -> Result<usize> {
    let tables: i64 = db.query_row(
        "select count(*) from sqlite_schema where name in ('live_jobs','live_plan')",
        [],
        |r| r.get(0),
    )?;
    if tables == 0 {
        return Ok(0);
    }
    ensure!(tables == 2, "incomplete live plan tables");
    let invalid: bool = db.query_row(
        "select exists(select 1 from live_jobs j left join events e on e.seq=j.head
        left join live_plan p on j.id=p.job and p.revision=0 where e.seq is null or p.job is null)",
        [],
        |r| r.get(0),
    )?;
    ensure!(!invalid, "missing job origin");
    let mut q = db.prepare("select job,revision,body from live_plan order by job,revision")?;
    let mut rows = q.query([])?;
    let mut count = 0;
    let mut previous = None;
    while let Some(row) = rows.next()? {
        let (job, rev, raw) = (
            row.get(0)?,
            u64::try_from(row.get::<_, i64>(1)?)?,
            row.get::<_, String>(2)?,
        );
        ensure!(
            rev == 0 || previous == Some((job, rev - 1)),
            "missing plan revision"
        );
        previous = Some((job, rev));
        if write {
            record_plan(db, job, rev, &raw)?;
        }
        if write || version >= 7 {
            verify_plan(db, job, rev, &raw)?;
        } else {
            projection(db, job, rev, &raw)?;
        }
        count += 1;
    }
    Ok(count)
}
