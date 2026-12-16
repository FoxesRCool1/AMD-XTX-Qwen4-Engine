//! A receipt belongs to this job until its decision is applied or stopped.
//! Rules resolve synchronously. A delayed result must never overtake a
//! prior input or allow the main loop to settle or dispatch in between.
use super::*;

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

    pub(super) async fn drive<F: Future<Output = Routed> + Unpin>(
        &mut self,
        input: &mut Input,
        main: impl Future<Output = Result<Value>>,
        mut resolve: impl FnMut(Routed) -> F,
    ) -> Result<Value> {
        let j = self.j.clone();
        let mut pending = VecDeque::new();
        tokio::pin!(main);
        let mut result = None;
        let mut receiving = true;
        let mut side = None;
        loop {
            if side.is_none()
                && let Some((id, text)) = self.queue.pop_front()
            {
                let snapshot = j.snapshot_with_pins();
                let mut backend = self.backend.clone();
                let mut thread = self.thread.clone();
                let timeout = self.timeout;
                side = Some(Box::pin(async move {
                    let answer = tokio::time::timeout(timeout, async {
                        let mut snap = snapshot?;
                        if snap.config.is_null() {
                            snap.config = backend.config().await?;
                        }
                        snap.answer(&mut backend, &text, &mut thread, id).await
                    })
                    .await
                    .unwrap_or_else(|_| Err(anyhow::anyhow!("side request timed out")));
                    (id, answer, thread)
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
                    Some(Ok(text)) if result.is_some() && text.trim()!="/side-cancel"=>{
                        self.number += 1;
                        notice(&j,self.number,"refused","Job ended. Submit again as a new turn.").await;
                    }
                    Some(Ok(text))=>{
                        let message = self.receive(text.trim());
                        if message.stop() {
                            pending.clear();
                            if self.apply(message).await {side=None;}
                        } else if result.is_some() {
                            if self.apply(message).await {side=None;}
                        } else {
                            let mut decision = resolve(message);
                            if pending.is_empty() {
                                // Apply ready rules in this poll, even in a burst.
                                tokio::select! {
                                    biased;
                                    value=&mut decision=>if self.apply(value).await {side=None;},
                                    _=std::future::ready(())=>pending.push_back(decision),
                                }
                            } else {
                                pending.push_back(decision);
                            }
                        }
                    }
                    Some(Err(e))=>return Err(e.into()), None=>receiving=false,
                },
                decision=async{pending.front_mut().unwrap().await},if !pending.is_empty()=>{
                    pending.pop_front();
                    if self.apply(decision).await {side=None;}
                }
                out=async{side.as_mut().unwrap().await},if side.is_some()=>{
                    side=None;
                    let (id,answer,thread)=out;
                    self.thread=thread;
                    match answer{
                        Ok(v)=>notice(&j,id,"side_done",&format!("Side complete · snapshot {}",v["source"])).await,
                        Err(e)=>notice(&j,id,"side_failed",&format!("Side incomplete · {e:#}")).await,
                    }
                }
                out=&mut main,if result.is_none() && pending.is_empty()=>result=Some(out),
            }
        }
    }
}
