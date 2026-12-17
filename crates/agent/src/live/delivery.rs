//! A receipt belongs to this job until its decision is applied or stopped.
//! Rules resolve synchronously. A delayed result must never overtake a
//! prior input or allow the main loop to settle or dispatch in between.
use super::*;

// TUI-only correlation. One channel receipt may produce several consecutive
// message IDs. No extra event, input or change to the journal or JSON protocol.
tokio::task_local! {
    pub(crate) static RECEIPT: std::cell::Cell<(u64,u64)>;
}

pub(super) fn detail(j: &Journal, id: u64, state: &str, text: &str) -> Value {
    let mut data = json!({"job":j.job,"id":id,"state":state,"text":text});
    let _ = RECEIPT.try_with(|cell| {
        let (first, last) = cell.get();
        if (first..=last).contains(&id) && first > 0 {
            data["receipt"] = json!(first);
            data["last"] = json!(last);
        }
        if state == "pending" {
            let plan = j.plan.borrow();
            if let Some((index, step)) =
                plan.steps.iter().enumerate().find(|(_, s)| s.message == id)
            {
                data["step"] = json!(index);
                data["kind"] = json!(step.intent);
            }
        }
    });
    data
}

pub(super) struct Routed {
    pub line: String,
    pub number: u64,
    pub parts: Vec<(Intent, String)>,
}

impl Routed {
    fn stop(&self) -> bool {
        matches!(self.parts.as_slice(), [(Intent::Stop, _)])
    }
}

impl Driver {
    pub(super) fn waiting(&self) -> bool {
        self.j
            .snapshot
            .borrow()
            .as_ref()
            .is_none_or(|s| !s.config.is_null() && s.config["h20_side"] != true)
    }

    fn receive(&mut self, line: &str) -> Routed {
        let number = self.number + 1;
        // The Git fixture owns its compound instruction and writes a single
        // journal event for it. Only detect priority commands here.
        let mode = self.mode;
        #[cfg(feature = "h20-demo")]
        let mode = if self.j.demo.is_some() {
            Mode::Explicit
        } else {
            mode
        };
        let parts: Vec<_> = router::route(line, mode, false)
            .into_iter()
            .map(|(intent, text)| (intent, text.to_owned()))
            .collect();
        self.number += parts.len() as u64;
        let _ = RECEIPT.try_with(|cell| cell.set((number, self.number)));
        Routed {
            line: line.to_owned(),
            number,
            parts,
        }
    }

    async fn apply(&mut self, message: Routed) -> bool {
        let number = message.number;
        match self.input(message).await {
            Ok(cancel) => cancel,
            Err(e) => {
                notice(&self.j, number, "refused", &format!("{e:#}")).await;
                false
            }
        }
    }

    pub(super) async fn drive<F: Future<Output = ()> + Unpin>(
        &mut self,
        input: &mut Input,
        main: impl Future<Output = Result<Value>>,
        mut ready: impl FnMut(u64) -> F,
    ) -> Result<Value> {
        let j = self.j.clone();
        let mut pending = VecDeque::<(Routed, F)>::new();
        tokio::pin!(main);
        let mut result: Option<Result<Value>> = None;
        // A refused fork can wait here without blocking STOP, /side-cancel
        // or the Main future. Keep the question's original snapshot.
        let (settled, main_state) = tokio::sync::watch::channel(None);
        let mut receiving = true;
        let mut side = None;
        loop {
            if let Some(next) = j.switch.next.take() {
                self.backend = next;
                self.thread = Default::default();
            }
            if side.is_none()
                && !j.switch.pending()
                && !j.switch.direct.get()
                && (result.is_some() || !self.waiting())
                && let Some((id, text)) = self.queue.pop_front()
            {
                let snapshot = j.snapshot_with_pins();
                let main_state = main_state.clone();
                let backend = self.backend.clone();
                let thread = self.thread.clone();
                let timeout = self.timeout;
                side = Some(Box::pin(async move {
                    let answer = tokio::time::timeout(timeout, async {
                        snapshot?.live(backend, thread, &text, id, main_state).await
                    })
                    .await
                    .unwrap_or_else(|_| Err(anyhow::anyhow!("side request timed out")));
                    (id, answer)
                }));
            }
            if side.is_none()
                && let Some(out) = result.take()
            {
                return out;
            }
            tokio::select! {
                biased;
                message=input.recv(),if receiving && pending.len() < 32=>match message{
                    Some(Ok(text))=>{
                        if text.trim() == "/side-cancel" && side.is_none() {
                            self.queue.pop_front();
                        }
                        let message = self.receive(text.trim());
                        if message.stop() {
                            pending.clear();
                            if self.apply(message).await {side=None;}
                            if let Some(Ok(out)) = &mut result {
                                out["live"] = j.summary();
                            }
                        } else if result.is_some() {
                            if message.line == "/side-cancel" || matches!(message.parts.as_slice(), [(Intent::Status, _)]) {
                                if self.apply(message).await {side=None;}
                            } else {
                                notice(&j,message.number,"refused","Job ended. Submit again as a new turn.").await;
                            }
                        } else {
                            // Timing can delay a receipt but cannot replace its
                            // intent, text or identity with a model prediction.
                            let mut decision = ready(message.number);
                            if pending.is_empty() {
                                // Apply ready rules in this poll, even in a burst.
                                tokio::select! {
                                    biased;
                                    ()=&mut decision=>if self.apply(message).await {side=None;},
                                    _=std::future::ready(())=>pending.push_back((message, decision)),
                                }
                            } else {
                                pending.push_back((message, decision));
                            }
                        }
                    }
                    Some(Err(e))=>return Err(e.into()), None=>receiving=false,
                },
                ()=async{(&mut pending.front_mut().unwrap().1).await},if !pending.is_empty()=>{
                    let (message, _) = pending.pop_front().unwrap();
                    if self.apply(message).await {side=None;}
                }
                out=async{side.as_mut().unwrap().await},if side.is_some()=>{
                    side=None;
                    let (id,answer)=out;
                    match answer{
                        Ok((source, thread))=>{
                            self.thread=thread;
                            notice(&j,id,"side_done",&format!("Side complete · snapshot {source}")).await;
                        }
                        Err(e)=>notice(&j,id,"side_failed",&format!("Side incomplete · {e:#}")).await,
                    }
                }
                out=&mut main,if result.is_none() && pending.is_empty()=>{
                    settled.send_replace(Some(out.is_ok()));
                    result=Some(out);
                },
            }
        }
    }
}
