//! Registration is inert. Connecting, selecting schemas and authorizing calls
//! are separate host decisions, and are reset on reconnect.
use super::*;
use std::{collections::BTreeMap, sync::Arc};
use tokio::{sync::Mutex, time::timeout};
mod transport;
use transport::{Spec, Transport, VERSION};

struct Client {
    wire: Transport,
    disconnected: bool,
    seq: u64,
    limit: Duration,
    tools: BTreeMap<String, Value>,
}
fn failure(label: &str, detail: &str) -> anyhow::Error {
    let text = ui::clean(detail);
    if safe_text(&text).is_err() {
        return anyhow::anyhow!("{label} (sensitive MCP content withheld)");
    }
    anyhow::anyhow!("{label} · {}", &text[..text.floor_char_boundary(1024)])
}

impl Client {
    fn alive(&mut self) -> bool {
        !self.disconnected && self.wire.alive()
    }
    async fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        ensure!(self.alive(), "MCP disconnected, reconnect explicitly");
        self.seq += 1;
        let msg = json!({"jsonrpc":"2.0","id":self.seq,"method":method,"params":params});
        match timeout(self.limit, self.wire.send(msg)).await {
            Ok(Ok(mut reply)) => {
                if let Some(error) = reply.get("error") {
                    return Err(failure(
                        "MCP server refused request",
                        error["message"].as_str().unwrap_or_default(),
                    ));
                }
                Ok(reply["result"].take())
            }
            Ok(Err(_)) => {
                self.disconnected = true;
                Err(inference::Failure::UncertainEffect.diagnostic(
                    "MCP protocol or transport error, outcome unknown, reconnect explicitly",
                ))
            }
            Err(_) => {
                self.cancel().await;
                Err(inference::Failure::UncertainEffect.diagnostic("MCP timeout, outcome unknown"))
            }
        }
    }
    async fn cancel(&mut self) {
        let msg = json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":self.seq}});
        let _ = timeout(Duration::from_millis(500), self.wire.send(msg)).await;
    }
    async fn connect(spec: &Spec) -> Result<Self> {
        let mut c = Self {
            wire: spec.open()?,
            disconnected: false,
            seq: 0,
            limit: Duration::from_millis(spec.timeout_ms),
            tools: BTreeMap::new(),
        };
        let hello=c.request("initialize",json!({"protocolVersion":VERSION,"capabilities":{},"clientInfo":{"name":"crimson","version":env!("CARGO_PKG_VERSION")}})).await?;
        ensure!(
            hello["protocolVersion"] == VERSION && hello["capabilities"]["tools"].is_object(),
            "unsupported MCP version or server"
        );
        timeout(
            c.limit,
            c.wire
                .send(json!({"jsonrpc":"2.0","method":"notifications/initialized"})),
        )
        .await??;
        c.discover().await?;
        Ok(c)
    }
    async fn discover(&mut self) -> Result<()> {
        let mut tools = BTreeMap::new();
        let mut params = json!({});
        for _ in 0..16 {
            let v = self.request("tools/list", params).await?;
            for schema in v["tools"].as_array().context("missing tools")? {
                safe_text(&schema.to_string())?;
                let key = schema["name"].as_str().context("missing name")?;
                session::name(key)?;
                ensure!(
                    schema["inputSchema"]["type"] == "object"
                        && schema.to_string().len() <= 16384
                        && tools.len() < 512,
                    "invalid or oversized schema"
                );
                ensure!(
                    tools.insert(key.into(), schema.clone()).is_none(),
                    "duplicate tool"
                );
            }
            let Some(cursor) = v["nextCursor"].as_str() else {
                self.tools = tools;
                return Ok(());
            };
            params = json!({"cursor":cursor});
        }
        bail!("catalog pagination limit")
    }
    async fn call(&mut self, name: &str, args: &Value) -> Result<Value> {
        let raw = self
            .request("tools/call", json!({"name":name,"arguments":args}))
            .await?;
        let text = raw["content"]
            .as_array()
            .context("missing MCP content")?
            .iter()
            .filter_map(|v| v["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        if raw["isError"] == true {
            return Err(failure("MCP tool reported failure", &text));
        }
        ensure!(!text.is_empty(), "only text MCP results supported");
        let text = ui::clean(&text);
        safe_text(&text)?;
        Ok(json!({"untrusted_text":text}))
    }
}

mod access;
mod catalog;
pub use access::{Loaded, safe_text};
fn excerpt(obj: &workspace::Objects, v: Value) -> Result<Value> {
    let s = v["untrusted_text"].as_str().context("not text")?;
    if s.len() <= 4096 {
        return Ok(v);
    }
    let id = obj.put(s)?;
    Ok(json!({"untrusted_text":&s[..s.floor_char_boundary(4096)],"bytes":s.len(),"object":id}))
}
#[derive(Default)]
pub struct Registry {
    connected: BTreeMap<String, (String, Arc<Mutex<Client>>)>,
    references: access::References,
}
pub fn home() -> Result<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME").context("no HOME")?);
    ensure!(home.is_absolute(), "invalid HOME");
    Ok(home.canonicalize().unwrap_or(home).join(".amd-engine"))
}
mod config;
use config::specs;
impl Registry {
    fn disconnect(&mut self, name: &str, policy: &mut tools::Policy) {
        policy.loaded.retain(|l| l.server != name);
        self.connected.remove(name);
    }

    pub async fn command(
        &mut self,
        arg: &str,
        root: &Path,
        obj: &workspace::Objects,
        policy: &mut tools::Policy,
    ) -> Result<Value> {
        let (op, rest) = arg.split_once(' ').unwrap_or((arg, ""));
        if op == "read" {
            let (id, offset) = rest.split_once(' ').context("read ID BYTE")?;
            ensure!(
                self.references.lock().unwrap().iter().any(|k| k == id),
                "unknown result"
            );
            let text = obj.text(id)?;
            let start = offset.parse::<usize>()?.min(text.len());
            return Ok(
                json!({"untrusted_text":&text[text.floor_char_boundary(start)..text.floor_char_boundary((start+4096).min(text.len()))]}),
            );
        }
        let (name, rest) = rest.split_once(' ').unwrap_or((rest, ""));
        if op == "stop" {
            self.disconnect(name, policy);
            return Ok(json!({"stopped":name}));
        }
        let catalog = specs(root, policy.trust)?;
        let specs = catalog.servers;
        let identity = access::identity;
        let mut stale = vec![];
        for (key, (id, client)) in &self.connected {
            let mut client = client.lock().await;
            if specs.get(key).and_then(|spec| identity(spec).ok()).as_ref() != Some(id)
                || !client.alive()
                || (op.is_empty() && !client.wire.listening().await)
            {
                stale.push(key.clone());
            }
        }
        for key in stale {
            self.disconnect(&key, policy);
        }
        if op.is_empty() {
            let mut rows = vec![];
            for (name, spec) in specs {
                let count = if let Some((_, c)) = self.connected.get(&name) {
                    Some(c.lock().await.tools.len())
                } else {
                    None
                };
                rows.push(json!({"name":name,"connected":count.is_some(),"tool_count":count,"spec":spec,"id":identity(&spec)?}));
            }
            return Ok(
                json!({"servers":rows,"errors":catalog.errors,"trusted_project":policy.trust,"loaded":policy.loaded.iter().map(Loaded::qualified).collect::<Vec<_>>() }),
            );
        }
        let spec = specs.get(name).context("unknown server")?;
        let id = identity(spec)?;
        if op == "inspect" || op == "restart" {
            let action = if op == "inspect" {
                "start"
            } else {
                "reconnect"
            };
            return Ok(
                json!({"spec":spec,"target":name,"confirm":format!("/mcp {action} {name} {id}")}),
            );
        }
        if matches!(op, "start" | "reconnect") {
            ensure!(id == rest, "inspect /mcp, then supply NAME ID");
            self.disconnect(name, policy);
            let client = Client::connect(spec).await?;
            let n = client.tools.len();
            self.connected
                .insert(name.into(), (id, Arc::new(Mutex::new(client))));
            return Ok(json!({"connected":name,"tool_count":n}));
        }
        let (old, client) = self.connected.get(name).context("start server first")?;
        ensure!(*old == id, "server identity changed, reconnect");
        let mut c = client.lock().await;
        if op == "list" {
            c.discover().await?;
            policy
                .loaded
                .retain(|l| l.server != name || c.tools.get(&l.name) == Some(&l.schema));
            return Ok(
                json!({"server":name,"loaded":policy.loaded.iter().filter(|l|l.server==name).map(|l|&l.name).collect::<Vec<_>>(),"tools":c.tools.keys().filter(|k|k.contains(rest)).collect::<Vec<_>>()}),
            );
        }
        let (key, data) = rest.split_once(' ').unwrap_or((rest, ""));
        let schema = c.tools.get(key).context("unknown tool")?.clone();
        if op == "load" || op == "unload" {
            policy.loaded.retain(|l| l.server != name || l.name != key);
            if op == "load" {
                let loaded = Loaded {
                    server: name.into(),
                    name: key.into(),
                    client: client.clone(),
                    schema,
                    grant: Default::default(),
                    config_id: id,
                    root: root.into(),
                    trusted: policy.trust,
                    persistent: spec.command.is_some() && policy.trust,
                    references: self.references.clone(),
                };
                ensure!(
                    policy.loaded.len() < 8
                        && !policy
                            .loaded
                            .iter()
                            .any(|l| l.qualified() == loaded.qualified()),
                    "schema limit or name conflict"
                );
                policy.loaded.push(loaded);
            }
            return Ok(
                json!({"loaded":policy.loaded.iter().map(Loaded::qualified).collect::<Vec<_>>() }),
            );
        }
        if op == "deny" {
            return policy
                .loaded
                .iter()
                .find(|l| l.server == name && l.name == key)
                .context("load tool first")?
                .deny(obj);
        }
        let args: Value =
            wire::parse(data.as_bytes()).map_err(|_| anyhow::anyhow!("expected JSON arguments"))?;
        safe_text(&args.to_string())?;
        ensure!(args.is_object(), "expected object");
        tools::schema::mcp_input(&schema["inputSchema"], &args)?;
        if op == "call" {
            let path = obj.0.parent().context("missing session")?.join("cancel");
            let _ = fs::remove_file(&path);
            let stop = async {
                while !path.exists() {
                    tokio::time::sleep(Duration::from_millis(25)).await
                }
            };
            let v = tokio::select! {
                v=c.call(key,&args)=>v?,
                _=stop=>{c.cancel().await;bail!("MCP cancelled, outcome unknown")}
                _=signals::stop()=>{c.cancel().await;bail!("MCP cancelled, outcome unknown")}
            };
            let v = excerpt(obj, v)?;
            if let Some(id) = v["object"].as_str() {
                access::remember(&self.references, id);
            }
            return Ok(v);
        }
        ensure!(
            matches!(op, "allow" | "session" | "project"),
            "use allow, session, project or deny"
        );
        let l = policy
            .loaded
            .iter()
            .find(|l| l.server == name && l.name == key)
            .context("load tool first")?;
        l.approve(obj, op, &args)?;
        Ok(json!({"approved":l.qualified(),"scope":op}))
    }
}
