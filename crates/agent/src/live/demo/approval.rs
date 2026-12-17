//! Only the disposable handoff fixture asks for post-switch permission.
//! The sole destination is the private origin.git and refs/heads/main.
//! A saved plan, a successful test and a switch never carry permission.
use super::*;

#[derive(Default)]
pub(super) enum Stage {
    #[default]
    Closed,
    Switch,
    Waiting(String),
    Approved(String),
}

impl Demo {
    pub(in crate::live) fn check_switch(&self, j: &Journal) -> Result<()> {
        ensure!(
            matches!(*self.approval.borrow(), Stage::Switch) && Self::push(j).is_some(),
            "No model switch at this fixture boundary"
        );
        Ok(())
    }

    pub(in crate::live) fn withdrawn(&self) {
        if !matches!(*self.approval.borrow(), Stage::Closed) {
            self.gate.notify_one();
        }
    }

    pub(super) fn approve(&self, j: &Journal, line: &str) -> Result<String> {
        let mut stage = self.approval.borrow_mut();
        let Stage::Waiting(oid) = &*stage else {
            bail!("No push awaiting approval")
        };
        ensure!(
            Self::push(j).is_some() && line == format!("/approve-push {oid} origin main"),
            "Approval does not match pending commit and destination"
        );
        *stage = Stage::Approved(oid.clone());
        self.gate.notify_one();
        Ok("Approved one push to fixture origin main".into())
    }

    pub(super) fn consume(&self, merged: &str) -> Result<()> {
        if self.case == "handoff" {
            ensure!(
                matches!(self.approval.take(), Stage::Approved(oid) if oid == merged),
                "Missing post-switch approval"
            );
        }
        Ok(())
    }

    pub(super) async fn authorize(&self, chat: &mut Chat, j: &Journal, oid: &str) -> Result<()> {
        let Some(push) = Self::push(j) else {
            return Ok(());
        };
        let test = j.active.get();
        ensure!(
            j.plan.borrow().steps[push].after.contains(&test),
            "test does not gate push"
        );
        self.approval.replace(Stage::Switch);
        notice(
            j,
            0,
            "barrier",
            &format!("Tested {oid}. Awaiting model switch"),
        )
        .await;
        let wait = Duration::from_secs(30);
        tokio::select! {
            _ = requested() => {}
            _ = self.gate.notified() => {}
            _ = tokio::time::sleep(wait) => {}
        }
        self.approval.take();
        if j.switch.pending() && !j.stopped() && Self::push(j) == Some(push) {
            let previous = chat.db.head;
            handoff::settle(chat, j).await;
            if chat.db.head != previous && !j.stopped() && Self::push(j) == Some(push) {
                self.approval.replace(Stage::Waiting(oid.into()));
                notice(
                    j,
                    0,
                    "barrier",
                    &format!("Awaiting /approve-push {oid} origin main"),
                )
                .await;
                let _ = tokio::time::timeout(wait, self.gate.notified()).await;
                if !j.stopped() && matches!(*self.approval.borrow(), Stage::Approved(_)) {
                    return Ok(());
                }
            }
        }
        self.approval.take();
        if Self::push(j) == Some(push) {
            j.cancel(push)?;
        }
        Ok(())
    }
}
