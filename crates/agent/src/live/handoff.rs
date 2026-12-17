//! The input driver can request a boundary but cannot mutate the session
//! binding. Only the owner of the current turn may publish a switch.
use super::*;
use std::cell::{Cell, RefCell};

#[derive(Default)]
pub(super) struct Switch {
    pending: Cell<Option<(u64, crate::handoff::Request)>>,
    wake: tokio::sync::Notify,
    pub next: RefCell<Option<Backend>>,
    refresh: Cell<bool>,
    pub changed: Cell<bool>,
    pub direct: Cell<bool>,
    active: Cell<bool>,
}

impl Switch {
    pub fn pending(&self) -> bool {
        self.pending.get().is_some()
    }
    pub fn request(&self, id: u64, text: &str) -> Result<()> {
        ensure!(
            !self.pending() && !self.direct.get() && !self.active.get(),
            "a switch is already pending"
        );
        let req = crate::handoff::Request::parse(text)?;
        ensure!(
            req.apply,
            "preview at idle, use --apply to switch during a job"
        );
        self.pending.set(Some((id, req)));
        self.wake.notify_waiters();
        Ok(())
    }
}

pub(crate) fn switching() -> bool {
    ACTIVE.try_with(|j| j.switch.pending()).unwrap_or(false)
}

pub(crate) async fn requested() {
    if let Ok(j) = ACTIVE.try_with(Rc::clone) {
        if !j.switch.pending() {
            j.switch.wake.notified().await;
        }
    } else {
        std::future::pending().await
    }
}

pub(crate) async fn boundary(job: &mut Job<'_>, receipt: Option<crate::handoff::Receipt<'_>>) {
    let Ok(j) = ACTIVE.try_with(Rc::clone) else {
        return;
    };
    let Some((id, request)) = j.switch.pending.get() else {
        return;
    };
    j.switch.active.set(true);
    j.snapshot.take();
    let result = job.change_model(request, receipt).await;
    j.switch.pending.set(None);
    j.switch.refresh.set(true);
    match result {
        Ok(report) => {
            j.switch.changed.set(true);
            j.switch.next.replace(Some(job.backend.clone()));
            notice(&j, id, "switched", &report.to_string()).await;
        }
        Err(e) => notice(&j, id, "refused", &format!("Model unchanged. {e:#}")).await,
    }
    j.switch.active.set(false);
}

// STOP is checked inside the switch. Let a completed tool publish its
// receipt before the outer cancellation path can drop the turn.
pub(crate) fn transferring() -> bool {
    ACTIVE.try_with(|j| j.switch.active.get()).unwrap_or(false)
}

pub(crate) fn refresh_model() -> bool {
    ACTIVE
        .try_with(|j| j.switch.refresh.replace(false))
        .unwrap_or(false)
}

pub(super) async fn settle(chat: &mut Chat, j: &Journal) {
    if j.switch.pending() && !j.switch.active.get() && !j.stopped() && chat.s.pending.is_none() {
        let mut job = Job {
            db: &mut chat.db,
            s: &mut chat.s,
            backend: &mut chat.backend,
            opt: &chat.opts,
        };
        boundary(&mut job, None).await;
    }
    if j.switch.changed.replace(false) {
        chat.reset_model();
    }
}
