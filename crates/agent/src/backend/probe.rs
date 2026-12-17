use super::*;
use registry::invalid;

// Probe the two read-only routes with fixed public text. No user messages,
// tool schemas, session IDs or local paths go into this negotiation.
pub(super) async fn verify_messages(transport: &Transport, model: &str) -> Result<String> {
    async fn template(transport: &Transport, probe: &Value) -> Result<Value> {
        transport.json("/apply-template", probe).await.map_err(|_| {
            invalid("text chat needs working /apply-template with distinct system and user roles")
        })
    }
    let probe = json!({"model":model,"messages":[
        {"role":"system","content":"sys_83dd"},
        {"role":"user","content":"ask_93be"}]});
    let rendered = template(transport, &probe).await?;
    let prompt = rendered["prompt"]
        .as_str()
        .ok_or_else(|| invalid("missing chat template prompt"))?;
    let intact = |prompt: &str| {
        prompt.matches("sys_83dd").count() == 1
            && prompt.matches("ask_93be").count() == 1
            && prompt.find("sys_83dd") < prompt.find("ask_93be")
    };
    ensure!(
        intact(prompt),
        invalid("chat template lost, reordered or duplicated system/user text")
    );
    let mut ordinary = probe;
    ordinary["messages"][0]["role"] = json!("user");
    let other = template(transport, &ordinary).await?;
    ensure!(
        other["prompt"]
            .as_str()
            .is_some_and(|p| intact(p) && p != prompt),
        invalid("chat template does not distinguish system and user roles")
    );
    let ids = transport
        .encode(prompt)
        .await
        .map_err(|_| invalid("text chat needs working /tokenize"))?;
    ensure!(!ids.is_empty(), invalid("empty chat tokenization"));
    Ok(hash(serde_json::to_vec(&(prompt, ids))?))
}
