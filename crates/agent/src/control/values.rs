use super::*;
#[derive(Default, Clone, Debug, Serialize, PartialEq)]
pub struct Settings {
    pub window: Option<u64>,
    pub temperature: Option<f64>,
    pub thinking: Option<u64>,
    pub swarm: bool,
}
impl Settings {
    pub fn limit(&self, mut config: Value) -> Result<Value> {
        if let Some(window) = self.window {
            ensure!(
                config["seq_ctx"].as_u64().is_some_and(|n| window <= n),
                "session limit now exceeds backend capacity"
            );
            config["seq_ctx"] = json!(window);
            config["session_limit"] = json!(true);
        }
        Ok(config)
    }
}
impl Options {
    pub fn configure(&self, req: &mut Value) {
        experiments::effort(req, self.effort.as_deref());
        if let Some(v) = self.settings.temperature {
            req["temperature"] = json!(v);
        }
        if let Some(v) = self.settings.thinking {
            let limit = req["max_tokens"].as_u64().unwrap_or(self.per_call);
            // When the turn or side question shrinks the output window, use
            // the server's default split and leave a quarter for the answer.
            let cap = if limit < self.per_call {
                limit * 3 / 4
            } else {
                limit.saturating_sub(1)
            };
            req["thinking_budget_tokens"] = json!(v.min(cap));
        }
    }
}
pub const LEVELS: [&str; 5] = ["auto", "off", "low", "high", "xhigh"];
pub fn effort(e: &str) -> Result<()> {
    ensure!(LEVELS[1..].contains(&e), "bad effort");
    Ok(())
}
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Values {
    pub effort: String,
    pub output: u64,
    #[serde(flatten)]
    pub settings: Settings,
}
impl Values {
    pub fn read(o: &Options) -> Self {
        Self {
            effort: o.effort.clone().unwrap_or_else(|| "auto".into()),
            output: o.per_call,
            settings: o.settings.clone(),
        }
    }
    pub(super) fn set(&self, o: &mut Options) {
        o.per_call = self.output;
        o.effort = (self.effort != "auto").then(|| self.effort.clone());
        o.settings = self.settings.clone();
    }
    pub fn edit(&mut self, fields: &str) -> Result<()> {
        let mut seen = std::collections::HashSet::new();
        for field in fields.split_whitespace() {
            let (key, v) = field
                .split_once('=')
                .context("use effort=low context=64k")?;
            ensure!(seen.insert(key), "duplicate setting {key}");
            match key {
                "effort" => {
                    if v != "auto" {
                        effort(v)?;
                    }
                    self.effort = v.into()
                }
                "context" => {
                    self.settings.window = match v {
                        "auto" => None,
                        _ => Some(match v.strip_suffix('k') {
                            Some(k) => {
                                k.parse::<u64>()?.checked_mul(1024).context("bad context")?
                            }
                            None => v.parse()?,
                        }),
                    }
                }
                "temperature" => {
                    self.settings.temperature = if v == "auto" { None } else { Some(v.parse()?) }
                }
                "thinking" => {
                    self.settings.thinking = if v == "auto" { None } else { Some(v.parse()?) }
                }
                "output" => self.output = v.parse()?,
                "swarm" => {
                    self.settings.swarm = match v {
                        "on" => true,
                        "off" => false,
                        _ => bail!("choose on or off"),
                    }
                }
                _ => bail!("unknown or startup-only setting {key}"),
            }
        }
        Ok(())
    }
}
