use super::*;

pub(crate) fn stopped() -> bool {
    ACTIVE.try_with(|j| j.stopped()).unwrap_or(false)
}

// A queued step or applied live correction must not silently reuse
// external tool grants from the original task.
pub(crate) fn automatic_step() -> bool {
    ACTIVE
        .try_with(|j| {
            j.active.get() != 0
                || j.plan
                    .borrow()
                    .steps
                    .iter()
                    .any(|s| s.phase == Phase::Applied)
        })
        .unwrap_or(false)
}

pub fn stale() -> bool {
    ACTIVE
        .try_with(|j| j.stopped() || j.pending().is_some() || j.switch.pending())
        .unwrap_or(false)
}

impl Journal {
    pub(super) fn preview(&self, extra: Option<(u64, &str)>) -> Result<session::State> {
        let mut state = self.pins.borrow().pin_copy();
        let p = self.plan.borrow();
        let changes = p
            .steps
            .iter()
            .skip(self.floor)
            .filter(|s| s.phase == Phase::Pending && s.intent == Intent::Pin)
            .map(|s| (s.message, s.instruction.as_str()))
            .chain(extra);
        for (number, line) in changes {
            let (cmd, arg) = line
                .split_once(char::is_whitespace)
                .context("pin requires a value")?;
            // These sources are private to the preview. Only the writer allocates event IDs.
            state.edit_pin(cmd, arg, i64::MAX - number as i64)?;
        }
        Ok(state)
    }
    pub(super) fn snapshot_with_pins(&self) -> Result<side::Snapshot> {
        let mut snap = self
            .snapshot
            .borrow()
            .clone()
            .context("no validated dialog snapshot yet")?;
        if let Some(frame) = self.preview(None)?.latest_frame() {
            let slot = snap.req["messages"]
                .as_array_mut()
                .unwrap()
                .last_mut()
                .unwrap();
            slot["content"] = json!(frame);
        }
        Ok(snap)
    }
}

pub async fn correct(db: &mut Store, s: &mut session::State) -> Result<bool> {
    let Ok(j) = ACTIVE.try_with(Rc::clone) else {
        return Ok(false);
    };
    ensure!(!j.stopped(), "job stopped");
    let mut changed = false;
    while let Some((id, text)) = j.pending() {
        let pin = j.plan.borrow().steps[id].intent == Intent::Pin;
        let mut next = s.clone();
        let data = if pin {
            let (cmd, arg) = text
                .split_once(char::is_whitespace)
                .context("pin requires a value")?;
            let source: i64 =
                j.db.query_row("SELECT COALESCE(MAX(seq),0)+1 FROM events", [], |r| {
                    r.get(0)
                })?;
            next.edit_pin(cmd, arg, source)?
        } else {
            Some(json!({"job":j.job,"step":id}))
        };
        if let Some(data) = data {
            let instruction = if pin {
                "Continue with the current user pins."
            } else {
                &text
            };
            next.anchor_for(instruction);
            next.messages
                .push(json!({"role":"user","content":instruction}));
            db.save(&next, if pin { "live_pin" } else { "steer" }, data, false)?;
            *s = next;
            changed = true;
            j.pins.replace(s.pin_copy());
            if pin {
                j.snapshot.take();
            }
        }
        j.write(|p| {
            p.steps[id].phase = Phase::Applied;
            Ok(())
        })?;

        notice(
            &j,
            j.message(id),
            "applied",
            if pin {
                "Pin revision processed"
            } else {
                "Correction applied. Replanning before the next tool."
            },
        )
        .await;
    }
    Ok(changed)
}
