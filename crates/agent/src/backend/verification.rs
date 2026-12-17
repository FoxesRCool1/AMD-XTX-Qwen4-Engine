//! A probe never reaches the agent loop, journal, event channel or tool dispatcher.
use super::*;
use registry::Profile;
use std::sync::{Arc, atomic::Ordering};

impl Backend {
    pub(crate) fn capabilities(&self, opts: &Options) -> Result<Value> {
        let p = self.adapter.profile()?;
        let mut report = p.caps.report(&p.fingerprint, opts, self.adapter.no_tools);
        report["measurements"] = p.performance.recent();
        Ok(report)
    }

    pub(crate) async fn probe_json(&self, per_call: u64) -> Result<()> {
        ensure!(!self.is_replay(), "replay cannot verify JSON mode");
        let p = self.adapter.profile()?;
        let _guard = p.caps.probe.lock().await;
        let limit = 32;
        ensure!(
            per_call >= limit,
            "JSON probe requires --per-call >= 32 and --tokens >= 64"
        );
        p.caps.can_probe(limit)?;
        // The two requests differ only in response_format. Matching the positive
        // example alone cannot distinguish an ignored option from an echo.
        let mut body = json!({"model":p.model,"stream":false,"max_tokens":limit,
            "temperature":0,"seed":11,"messages":[{"role":"user","content":
            "Echo MA04 as plain text. If constrained to a JSON object, use {\"echo\":\"MA04\"}."}]});
        let run = async {
            for structured in [false, true] {
                ensure!(!p.stale.load(Ordering::Acquire), Failure::InvalidTemplate);
                if structured {
                    body["response_format"] = json!({"type":"json_object"});
                }
                let bytes = self.transport.probe_response(&body).await?;
                let mut decoder = wire::Decoder::new(true, None);
                decoder.push(&bytes, false, 0)?;
                let r = decoder.finish_turn(false, false, false)?;
                let valid = if structured {
                    #[derive(Deserialize)]
                    #[serde(deny_unknown_fields)]
                    struct Echo {
                        echo: String,
                    }
                    serde_json::from_str::<Echo>(&r.text).is_ok_and(|v| v.echo == "MA04")
                } else {
                    r.text.trim() == "MA04"
                };
                ensure!(
                    valid
                        && r.usage["completion_tokens"]
                            .as_u64()
                            .is_some_and(|n| (1..=limit).contains(&n)),
                    Failure::InvalidOutput
                );
            }
            Ok::<_, anyhow::Error>(())
        };
        let outcome = tokio::time::timeout(Duration::from_secs(10), run)
            .await
            .map_err(|_| Failure::Timeout)?;
        if let Err(e) = &outcome
            && matches!(
                Failure::classify(e),
                Some(
                    Failure::Transport
                        | Failure::Overloaded
                        | Failure::Timeout
                        | Failure::Cancelled
                        | Failure::OutOfMemory
                )
            )
        {
            return Err(Failure::classify(e).unwrap().into());
        }
        ensure!(!p.stale.load(Ordering::Acquire), Failure::InvalidTemplate);
        p.caps.observed_json(outcome.is_ok());
        Ok(())
    }
}

pub struct Checked {
    profile: Arc<Profile>,
    decoder: wire::Decoder,
    structured: bool,
    closing: bool,
}

impl Checked {
    pub(super) fn new(
        profile: Arc<Profile>,
        no_tools: bool,
        id: Option<&str>,
        req: &Value,
    ) -> Self {
        let structured = req.get("response_format").is_some();
        let closing = req["metadata"]["closing"] == true;
        let offered = req["tools"]
            .as_array()
            .is_some_and(|tools| !tools.is_empty());
        let mut decoder = wire::Decoder::new(
            no_tools
                || structured
                || !profile.caps.tools()
                || (!offered && !closing)
                || req["tool_choice"] == "none",
            id,
        );
        if req.get("h20_side").is_some() {
            decoder.side_channel();
        }
        Self {
            profile,
            decoder,
            structured,
            closing,
        }
    }
}
impl EventDecoder for Checked {
    fn fail(&mut self) {
        self.decoder.fail();
    }
    fn text(&self) -> &str {
        self.decoder.text()
    }
    fn push(&mut self, bytes: &[u8], stream: bool, ms: u64) -> Result<()> {
        if self.profile.stale.load(Ordering::Acquire) {
            self.fail();
            return Err(Failure::InvalidTemplate.into());
        }
        self.decoder.push(bytes, stream, ms)
    }
    fn finish(mut self, stream: bool, recover: bool, superseded: bool) -> Result<Reply> {
        if self.profile.stale.load(Ordering::Acquire) {
            self.fail();
            return Err(Failure::InvalidTemplate.into());
        }
        let result =
            self.decoder
                .finish_checked(stream, recover, superseded, |reply| {
                    if self.structured
                        && !wire::parse(reply.text.as_bytes()).is_ok_and(|v| v.is_object())
                    {
                        return Err(Failure::InvalidOutput
                            .diagnostic("backend contradicted JSON object mode"));
                    }
                    Ok(())
                });
        if self.structured && result.is_err() {
            self.profile.caps.observed_json(false);
        }
        let mut reply = result?;
        // A closing request can only select a report line. Count tokens
        // even for a rejected tool response, then discard the payload.
        if self.closing && reply.finish == "tool_calls" {
            reply.calls.clear();
            reply.text.clear();
        }
        reply.serial_only = self.profile.caps.require("parallel_calls").is_err();
        Ok(reply)
    }
}
