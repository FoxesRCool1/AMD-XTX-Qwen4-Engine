use super::*;
impl Capabilities {
    pub fn check_output(&self, req: &Value) -> Result<()> {
        if let Some(n) = req.get("max_tokens") {
            ensure!(
                n.as_u64()
                    .is_some_and(|n| n > 0 && self.rows["output"].limit.is_none_or(|max| n <= max)),
                Failure::ContextTooLong.diagnostic("request exceeds output limit")
            );
        }
        if let Some(mode) = req.get("response_format") {
            ensure!(
                mode == &json!({"type":"json_object"})
                    && self.json_decision().enabled
                    && req["stream"] != true,
                Failure::MissingCapability
                    .diagnostic("requires verified non-streaming JSON object mode")
            );
        }
        Ok(())
    }

    pub(super) fn json_decision(&self) -> Decision {
        decide(PROTOCOL, *self.json.read().unwrap(), LOCAL, true)
    }

    pub fn can_probe(&self, n: u64) -> Result<()> {
        ensure!(
            !matches!(self.json.read().unwrap().state, Unsupported | Blocked),
            Failure::MissingCapability.diagnostic("JSON mode disabled or blocked")
        );
        self.check_output(&json!({"max_tokens":n}))
    }
    pub fn observed_json(&self, valid: bool) {
        let mut current = self.json.write().unwrap();
        if current.state != Blocked {
            *current = if valid {
                fact(
                    Verified,
                    "paired probe",
                    "plain control and strict JSON echo matched",
                )
            } else {
                fact(
                    Blocked,
                    "response",
                    "JSON contract contradicted, reconnect to retest",
                )
            };
        }
    }
}
