//! Grants are bound to an exact tool schema, configuration, target and arguments.
//! Project rules live in the private project store, never in the checkout.
use super::*;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
pub(super) type References = Arc<std::sync::Mutex<std::collections::VecDeque<String>>>;

pub(super) fn remember(refs: &References, id: &str) {
    let mut keys = refs.lock().unwrap();
    if keys.len() >= 64 {
        keys.pop_front();
    }
    keys.push_back(id.into());
}
pub fn safe_text(text: &str) -> Result<()> {
    let lower = text.to_lowercase();
    ensure!(
        ![
            "password",
            "secret",
            "token=",
            "api_key",
            "api-key",
            "bearer ",
            "authorization",
            "private key"
        ]
        .iter()
        .any(|s| lower.contains(s))
            && !lower
                .match_indices("sk-")
                .any(|(i, _)| { !lower[..i].ends_with(char::is_alphanumeric) }),
        "sensitive MCP content withheld"
    );
    Ok(())
}
fn argument_hash(args: &Value) -> String {
    let mut canonical = args.clone();
    canonical.sort_all_objects();
    hash(canonical.to_string())
}

pub(super) fn identity(spec: &Spec) -> Result<String> {
    let mut key = serde_json::to_vec(spec)?;
    if let Some(cmd) = &spec.command {
        let meta = fs::metadata(cmd)?;
        key.extend_from_slice(
            format!(
                ":{}:{}:{}:{}",
                meta.dev(),
                meta.ino(),
                meta.ctime(),
                meta.ctime_nsec()
            )
            .as_bytes(),
        );
    }
    Ok(hash(key)[..16].to_owned())
}

// The outer job can be dropped on cancellation or deadline. Hold the lock
// until cancellation has been sent so a later call cannot inherit the ID.
struct Active(Option<tokio::sync::OwnedMutexGuard<Client>>);
impl Drop for Active {
    fn drop(&mut self) {
        if let Some(mut c) = self.0.take() {
            tokio::spawn(async move {
                c.cancel().await;
            });
        }
    }
}
#[derive(Clone)]
pub struct Loaded {
    pub(super) server: String,
    pub(super) name: String,
    pub(super) client: Arc<Mutex<Client>>,
    pub(super) schema: Value,
    pub(super) root: PathBuf,
    pub(super) trusted: bool,
    pub(super) persistent: bool,
    pub(super) config_id: String,
    pub(super) references: References,
    pub(super) grant: Arc<std::sync::Mutex<Option<(String, bool)>>>,
}
impl Loaded {
    pub fn qualified(&self) -> String {
        format!("mcp__{}__{}", self.server, self.name)
    }
    pub fn function(&self) -> Value {
        json!({"type":"function","function":{"name":self.qualified(),"description":"External tool. Only explicitly approved arguments are permitted.","parameters":self.schema["inputSchema"]}})
    }
    pub async fn invoke(&self, obj: &workspace::Objects, args: &Value) -> Result<Value> {
        tools::schema::mcp_input(&self.schema["inputSchema"], args)?;
        let current = specs(&self.root, self.trusted)?;
        ensure!(
            identity(
                current
                    .servers
                    .get(&self.server)
                    .context("server removed")?
            )? == self.config_id,
            "server changed, inspect again"
        );
        let digest = argument_hash(args);
        {
            let mut slot = self.grant.lock().unwrap();
            if let Some((id, repeat)) = slot.as_ref() {
                ensure!(*id == digest, "MCP arguments differ from approval");
                if !repeat {
                    *slot = None;
                }
            } else {
                ensure!(
                    self.persistent
                        && fs::read_to_string(self.rule(obj)?).ok().as_ref() == Some(&digest),
                    "MCP call requires /mcp allow"
                );
            }
        }
        let client = self.client.clone().lock_owned().await;
        ensure!(
            client.tools.get(&self.name) == Some(&self.schema),
            "changed schema"
        );
        let mut active = Active(Some(client));
        let result = active.0.as_mut().unwrap().call(&self.name, args).await;
        active.0.take();
        let data = excerpt(obj, result?)?;
        if let Some(id) = data["object"].as_str() {
            remember(&self.references, id);
        }
        Ok(data)
    }
    fn rule(&self, obj: &workspace::Objects) -> Result<PathBuf> {
        let project = obj
            .0
            .parent()
            .and_then(Path::parent)
            .context("missing project")?;
        let key = hash(json!([self.server, self.name, self.config_id, self.schema]).to_string());
        Ok(project.join(format!(".grant-{key}")))
    }
    pub(super) fn approve(
        &self,
        obj: &workspace::Objects,
        scope: &str,
        args: &Value,
    ) -> Result<()> {
        use std::io::Write;
        let digest = argument_hash(args);
        let mut grant = self.grant.lock().unwrap();
        if scope == "project" {
            ensure!(
                self.persistent,
                "project rules require trusted project and isolated stdio"
            );
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(self.rule(obj)?)
                .context("rule exists or storage unavailable, use /mcp deny before replacing")?;
            file.write_all(digest.as_bytes())?;
            file.sync_all()?;
            *grant = None;
        } else {
            *grant = Some((digest, scope == "session"));
        }
        Ok(())
    }
    pub(super) fn deny(&self, obj: &workspace::Objects) -> Result<Value> {
        *self.grant.lock().unwrap() = None;
        if self.persistent
            && let Err(e) = fs::remove_file(self.rule(obj)?)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err(e.into());
        }
        Ok(json!({"denied":self.qualified()}))
    }
}

#[test]
fn secret_prefix_starts_a_word_and_grants_ignore_only_object_order() {
    for text in ["task-list", "disk-usage", "risk-score", "TASK-SERVER"] {
        safe_text(text).unwrap();
    }
    for text in ["sk-abc", "key=SK-abc", "private key", "bearer abc"] {
        assert!(safe_text(text).is_err());
    }
    let a = json!({"x":42,"nested":[{"b":2,"a":1},true]});
    let b = json!({"nested":[{"a":1,"b":2},true],"x":42});
    assert_eq!(argument_hash(&a), argument_hash(&b));
    assert_ne!(
        argument_hash(&a),
        argument_hash(&json!({"x":42,"nested":[true,{"a":1,"b":2}]}))
    );
}
