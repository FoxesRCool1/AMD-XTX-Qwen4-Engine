//! What the connected servers offer, as untrusted registry entries. Grants stay in `access`.
use super::*;
use ::routing::Entry;

impl Registry {
    pub async fn tools(&self) -> Result<BTreeMap<String, Vec<Entry>>> {
        let mut map = BTreeMap::new();
        for (name, (_, client)) in &self.connected {
            let client = client.lock().await;
            let source = format!("mcp.{name}");
            let list = client
                .tools
                .iter()
                .map(|(key, tool)| {
                    serde_json::from_value::<Entry>(json!({"name":key,
                        "description":tool["description"].as_str().unwrap_or_default(),
                        "parameters":tool["inputSchema"],"effects":["network"]}))?
                    .seal(&source, false)
                })
                .collect::<Result<Vec<_>>>()?;
            map.insert(source, list);
        }
        Ok(map)
    }
}
