//! For an explicit history question, surface a single relevant decision
//! beside the question. Never turn assistant or tool text into instructions.
use super::*;

fn terms(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|word| {
        word.len() >= 4
            && !matches!(
                *word,
                "what"
                    | "which"
                    | "when"
                    | "earlier"
                    | "previous"
                    | "before"
                    | "decide"
                    | "decided"
                    | "choose"
                    | "chose"
                    | "that"
                    | "your"
                    | "have"
                    | "with"
                    | "only"
                    | "decision"
                    | "selected"
                    | "reply"
                    | "from"
                    | "this"
                    | "welche"
                    | "haben"
                    | "früher"
                    | "damals"
                    | "zuvor"
                    | "entscheidung"
                    | "entschieden"
            )
    })
}

fn relevant(s: &State) -> Option<(&Value, &str)> {
    let last = s.messages.last()?;
    if last["role"] != "user" {
        return None;
    }
    let query = last["content"].as_str()?.to_lowercase();
    let history = [
        "earlier", "previous", "did we", "did you", "before?", "früher", "damals", "zuvor",
    ]
    .iter()
    .any(|key| query.contains(key));
    let decision = ["decide", "decision", "entschieden", "entscheidung"]
        .iter()
        .any(|key| query.contains(key));
    if !history && !decision {
        return None;
    }
    let keywords = terms(&query).collect::<std::collections::HashSet<_>>();
    // A bare decision question has no topic words. Only in that case
    // use the most recent decision, never an unrelated open step.
    let generic = keywords.is_empty() && decision && (history || query.trim_end().ends_with('?'));
    let mut best = None;
    let mut high = 0;
    for origin in s.context["origins"].as_array()? {
        let index = origin["index"].as_u64()? as usize;
        let msg = s.messages.get(index)?;
        if msg["role"] != "assistant" {
            continue;
        }
        for line in msg["content"].as_str()?.lines() {
            if line.len() > 512 || !reduce::important(line) {
                continue;
            }
            let lowered = line.to_lowercase();
            let score = terms(&lowered)
                .filter(|word| keywords.contains(word))
                .count();
            if (score > 0 && score >= high) || (generic && reduce::decision(&lowered)) {
                best = Some((origin, line));
                high = score;
            }
        }
    }
    best
}

pub(crate) async fn surface(
    obj: &workspace::Objects,
    s: &State,
    b: &Backend,
    req: &mut Value,
    usable: usize,
    prefix: Option<&mut backend::Prefix>,
) -> Result<Option<(Vec<u32>, Value)>> {
    let Some((origin, line)) = relevant(s) else {
        return Ok(None);
    };
    let key = origin["archive"].as_str().context("missing archive")?;
    let original: Vec<Value> = serde_json::from_slice(&obj.get(key)?)?;
    let item = original
        .get(
            origin["original_index"]
                .as_u64()
                .context("missing origin")? as usize,
        )
        .context("invalid origin")?;
    ensure!(
        item["role"] == "assistant"
            && item["content"]
                .as_str()
                .is_some_and(|text| text.lines().any(|l| l == line)),
        "unverified excerpt"
    );
    let mut candidate = req.clone();
    let messages = candidate["messages"].as_array_mut().context("messages")?;
    let text = format!(
        "Historical excerpt from my earlier answer (later user corrections take precedence):\n{line}"
    );
    messages.insert(
        messages.len() - 1,
        json!({"role":"assistant","content":text}),
    );
    let ids = b.token_ids(&candidate, prefix).await?;
    if ids.len() > usable {
        return Ok(None);
    }
    *req = candidate;
    Ok(Some((ids, origin.clone())))
}

#[test]
fn latest_excerpt_matches_specific_and_topic_free_decision_questions() {
    let decision = "Decision: choose the amber queue.";
    let mut s = State {
        messages: vec![
            json!({"role":"assistant","content":"Decision: choose the blue queue."}),
            json!({"role":"user","content":"Reconsider."}),
            json!({"role":"assistant","content":format!("[…]\n{decision}\nNext step: run tests.")}),
            json!({"role":"user","content":""}),
        ]
        .into(),
        context: json!({"origins":[{"index":0},{"index":2}]}),
        ..Default::default()
    };
    for query in [
        "What queue did we decide on earlier?",
        "What did we decide earlier?",
    ] {
        s.messages.get_mut(3).unwrap()["content"] = json!(query);
        assert_eq!(relevant(&s).map(|(_, line)| line), Some(decision));
    }
    for query in [
        "What parser did we decide on earlier?",
        "Inspect the queue.",
        "Earlier?",
        "Decide.",
    ] {
        s.messages.get_mut(3).unwrap()["content"] = json!(query);
        assert!(relevant(&s).is_none());
    }
}
