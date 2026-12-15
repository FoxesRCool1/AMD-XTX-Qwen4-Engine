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
    if ![
        "earlier",
        "previous",
        "did we",
        "did you",
        "decide",
        "decision",
        "before?",
        "früher",
        "damals",
        "zuvor",
        "entschieden",
        "entscheidung",
    ]
    .iter()
    .any(|key| query.contains(key))
    {
        return None;
    }
    let keywords = terms(&query).collect::<std::collections::HashSet<_>>();
    let mut best = None;
    let mut high = 0;
    for origin in s.context["origins"].as_array()? {
        let index = origin["index"].as_u64()? as usize;
        let msg = s.messages.get(index)?;
        if msg["role"] != "assistant" || index + 2 >= s.messages.len() {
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
            if score > 0 && score >= high {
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
    let ids = b.tokens(&candidate).await?;
    if ids.len() > usable {
        return Ok(None);
    }
    *req = candidate;
    Ok(Some((ids, origin.clone())))
}
