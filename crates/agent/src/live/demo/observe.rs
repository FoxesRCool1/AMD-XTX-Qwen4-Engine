use super::*;

// An interrupted fixture may leave a started reservation after updating
// the bare remote. Observe the exact ref without launching Git or retrying.
pub(in crate::live) fn observe(mut report: Value, plan: &plan::Plan) -> Value {
    let observed = || -> Option<Value> {
        let commit = plan.steps.first()?;
        if commit.operation != Some(Operation::Commit) {
            return None;
        }
        let push = plan
            .steps
            .iter()
            .find(|s| s.operation == Some(Operation::Push) && s.phase == Phase::Started)?;
        let merge = plan.steps.get(1)?;
        if !push.after.contains(&1)
            || merge.operation != Some(Operation::Merge)
            || merge.phase != Phase::Completed
        {
            return None;
        }
        let want = merge.oid.as_ref()?;
        let id = commit
            .instruction
            .strip_prefix("Commit synthetic feature in /tmp/h20-demo-")?
            .strip_suffix("/one")?;
        if !id.bytes().all(|c| c.is_ascii_digit() || c == b'-') {
            return None;
        }
        let path = PathBuf::from(format!("/tmp/h20-demo-{id}/origin.git/refs/heads/main"));
        if path.canonicalize().ok()? != path || fs::metadata(&path).ok()?.len() > 65 {
            return None;
        }
        let oid = fs::read_to_string(path).ok()?;
        let oid = oid.trim();
        if !matches!(oid.len(), 40 | 64) || !oid.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        Some(json!({"remote_oid":oid,"target_reached":oid==want,"retry":false}))
    };
    if let Some(value) = observed() {
        report["observation"] = value;
    }
    report
}
