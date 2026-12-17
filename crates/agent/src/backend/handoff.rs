//! A saved endpoint is a constraint on subsequent discovery, never an URL.
use super::*;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Selection {
    pub port: std::num::NonZeroU16,
    pub adapter: String,
    pub fingerprint: String,
}

impl Selection {
    pub fn reconnect(&self, no_tools: bool) -> Result<Backend> {
        let mut b = Backend::http_adapter(self.port.get(), Some(self.adapter.parse()?));
        b.restrict_tools(no_tools);
        b.adapter.expected = Some(self.fingerprint.clone());
        Ok(b)
    }
}

impl Backend {
    pub fn destination(&self) -> String {
        match self.transport {
            Transport::Http(port) => format!("127.0.0.1:{port}"),
            Transport::Replay(_) => "replay".into(),
            #[cfg(any(test, feature = "native"))]
            Transport::Native(_) => "private native worker".into(),
        }
    }

    pub fn no_tools(&self) -> bool {
        self.adapter.no_tools
    }

    pub fn pin_selection(&mut self, selection: &Selection) {
        self.adapter.expected = Some(selection.fingerprint.clone());
    }

    pub fn retire(&self) {
        self.adapter.revoke();
    }

    pub fn selection(&self) -> Result<Selection> {
        let Transport::Http(port) = self.transport else {
            bail!("expected a local HTTP target")
        };
        let p = self.adapter.profile()?;
        Ok(Selection {
            port: port.try_into()?,
            adapter: match p.format {
                Format::Engine => "engine",
                Format::Messages => "messages",
                #[cfg(test)]
                _ => bail!("test adapter"),
            }
            .into(),
            fingerprint: p.fingerprint.clone(),
        })
    }

    pub fn validate_input(&self, req: &Value) -> Result<()> {
        self.prepare(req).map(drop)
    }

    // Decode privately. Even a server that returns a tool call or malformed SSE
    // cannot emit an event or present a proposal to the dispatcher.
    pub async fn test_load(&self, config: &Value) -> Result<()> {
        let max = self.plan(config, 32, false)?.output;
        let mut req = json!({"model":chat_model(config),"stream":false,"max_tokens":max,
            "temperature":0,"messages":[{"role":"user","content":"Reply with only OK."}]});
        if self.adapter.profile()?.format == Format::Engine {
            experiments::effort(&mut req, Some("off"));
        }
        let bytes = self
            .transport
            .probe_response(&self.prepare(&req)?.body)
            .await?;
        let mut decoder = self.adapter.decoder(None, &req)?;
        decoder.push(&bytes, false, 0)?;
        let reply = decoder.finish(false, false, false)?;
        ensure!(
            reply.finish == "stop"
                && reply.calls.is_empty()
                && reply.text.trim() == "OK"
                && reply.usage["completion_tokens"]
                    .as_u64()
                    .is_some_and(|n| (1..=max).contains(&n)),
            "target failed the tool-free OK probe"
        );
        Ok(())
    }
}
