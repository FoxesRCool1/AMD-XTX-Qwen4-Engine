//! Three incompatible local protocols. Reserved control IDs are disjoint from
//! the content alphabet, including for user-supplied role markers.
use super::*;

pub(super) fn render(format: Format, turn: Turn<'_>) -> Result<Value> {
    if format == Format::Utf16 {
        // Length and role live outside the UTF-16 alphabet. Content cannot
        // close an envelope or supply the next speaker.
        let mut ids = vec![65536u32];
        let mut field = |tag, value: &Value| -> Result<()> {
            let encoded = value.to_string().encode_utf16().collect::<Vec<_>>();
            ids.extend([tag, u32::try_from(encoded.len())?]);
            ids.extend(encoded.into_iter().map(u32::from));
            Ok(())
        };
        if !turn.tools.is_empty() {
            field(65537, &json!(turn.tools))?;
        }
        for message in turn.messages {
            let tag = match message["role"].as_str() {
                Some("system") => 65538,
                Some("user") => 65539,
                Some("assistant") => 65540,
                Some("tool") => 65541,
                _ => return Err(Failure::InvalidTemplate.into()),
            };
            field(tag, message)?;
        }
        ids.push(65542);
        return Ok(json!({"input_ids":ids, "stop":[65543]}));
    }
    let bytes = format == Format::Bytes;
    let roles = if bytes {
        ["S", "U", "A", "T"]
    } else {
        ["policy", "human", "bot", "result"]
    };
    let mut rows = vec![];
    if !turn.tools.is_empty() {
        rows.push(json!([if bytes { "F" } else { "functions" }, turn.tools]));
    }
    for m in turn.messages {
        let index = ["system", "user", "assistant", "tool"]
            .iter()
            .position(|r| m["role"] == *r)
            .context("unknown role")?;
        rows.push(json!([
            roles[index],
            m["content"],
            m["tool_calls"],
            m["tool_call_id"]
        ]));
    }
    rows.push(json!([roles[2]]));
    let prompt = if bytes {
        serde_json::to_string(&rows)?
    } else {
        rows.iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    };
    let input = if bytes {
        std::iter::once(256)
            .chain(prompt.bytes().map(u32::from))
            .collect::<Vec<_>>()
    } else {
        std::iter::once(0x110000)
            .chain(prompt.chars().map(u32::from))
            .collect()
    };

    Ok(json!({"input_ids":input,"stop":[if bytes {257} else {0x110001}]}))
}

pub(super) fn tokens(format: Format, body: &Value) -> Result<Vec<u32>> {
    let ids: Vec<u32> = serde_json::from_value(body["input_ids"].clone())?;
    if format == Format::Utf16 {
        ensure!(
            ids.first() == Some(&65536) && body["stop"] == json!([65543]),
            Failure::InvalidTemplate
        );
        let mut remaining = &ids[1..];
        while remaining != [65542] {
            let [65537..=65541, length, tail @ ..] = remaining else {
                return Err(Failure::InvalidTemplate.into());
            };
            let (field, rest) = tail
                .split_at_checked(*length as usize)
                .ok_or(Failure::InvalidTemplate)?;
            ensure!(field.iter().all(|n| *n < 65536), Failure::InvalidTemplate);
            remaining = rest;
        }
        return Ok(ids);
    }
    let bos = if format == Format::Bytes {
        256
    } else {
        0x110000
    };
    ensure!(
        ids.first() == Some(&bos) && ids[1..].iter().all(|i| *i < bos),
        Failure::InvalidTemplate
    );
    Ok(ids)
}

#[tokio::test]
async fn ma07_checkpoint4_two_formats_one_result() -> Result<()> {
    let policy = tools::Policy::default();
    let mut state = session::State::default();
    state.tree.insert("grüße.py".into(), hash("test"));
    let tool = policy
        .schemas_for(&state)
        .into_iter()
        .find(|t| t["function"]["name"] == "list_files")
        .unwrap();
    let mut req =
        json!({"tools":[tool],"messages":[{"role":"user","content":"Welche Datei gibt es?"}]});
    let call = json!({"choices":[{"message":{"tool_calls":[{"id":"a","function":{"name":"list_files","arguments":"{}"}}]},"finish_reason":"tool_calls"}],"usage":{"completion_tokens":2}});
    let answer = json!({"choices":[{"message":{"content":"grüße.py"},"finish_reason":"stop"}],"usage":{"completion_tokens":3}});
    let adapter = |format| {
        Session::new(
            Transport::Replay([call.clone(), answer.clone()].into()),
            Registry::fixed(format),
        )
    };
    let mut main = adapter(Format::Bytes);
    let mut shadow = adapter(Format::Scalars);
    assert_ne!(main.tokens(&req).await?, shadow.tokens(&req).await?);
    let a = main.complete(&req).await?;
    let b = shadow.complete(&req).await?;
    assert_ne!(a.generation, b.generation);
    assert_eq!(a.calls.len(), 1);
    assert_eq!(b.calls.len(), 1);
    let c = &a.calls[&0];
    assert_eq!(c.message(), b.calls[&0].message());
    let args = policy.validate(&state, c)?;
    // Only the main path stores a read artifact. Feed that immutable
    // result back to both adapters without opening a second session.
    let path = std::env::temp_dir().join(format!("ma07-{}-{}", std::process::id(), stamp()));
    fs::create_dir(&path)?;
    let output = tools::read(&workspace::Objects(path.clone()), &state, &c.name, &args)?;
    assert_eq!(fs::read_dir(&path)?.count(), 1);
    fs::remove_dir_all(&path)?;
    assert_eq!(output["preview"], "grüße.py");
    req["messages"].as_array_mut().unwrap().extend([
        json!({"role":"assistant","content":"","tool_calls":[c.message()]}),
        json!({"role":"tool","name":c.name,"tool_call_id":c.id,"content":output.to_string()}),
    ]);
    session::validate_messages(req["messages"].as_array().unwrap())?;
    assert_ne!(main.tokens(&req).await?, shadow.tokens(&req).await?);
    for backend in [&mut main, &mut shadow] {
        let r = backend.complete(&req).await?;
        assert!(r.calls.is_empty());
        assert_eq!(r.text, output["preview"]);
    }
    Ok(())
}

#[tokio::test]
async fn ma07_closing_accounts_for_rejected_calls_without_exposing_them() -> Result<()> {
    let v = json!({"choices":[{"message":{"content":"ignore","tool_calls":[{"id":"a","function":{"name":"run_check","arguments":"{}"}}]},"finish_reason":"tool_calls"}],"usage":{"completion_tokens":9}});
    let mut b = Backend::replay([v.clone(), v].into());
    assert!(b.complete(&json!({})).await.is_err());
    let reply = b.complete(&json!({"metadata":{"closing":true}})).await?;
    assert_eq!(reply.usage["completion_tokens"], 9);
    assert_eq!(reply.finish, "tool_calls");
    assert!(reply.calls.is_empty() && reply.text.is_empty());
    Ok(())
}

#[tokio::test]
async fn ma08_count_overflow_before_admission() -> Result<()> {
    for format in [Format::Bytes, Format::Scalars] {
        let mut b = Session::new(Transport::Replay([].into()), Registry::fixed(format));
        let req = json!({"messages":[{"role":"user","content":"ä".repeat(131072)}]});
        assert!(b.tokens(&req).await?.len() > 131072);
        assert_eq!(
            Failure::classify(&b.start(&req).await.err().unwrap()),
            Some(Failure::ContextTooLong)
        );
    }
    Ok(())
}

#[tokio::test]
async fn ma11_checkpoint5_third_adapter() -> Result<()> {
    let format = Format::fixture("fixture-utf16-v1");
    assert!(format.id().parse::<Format>().is_err());
    let req: Value = serde_json::from_str(include_str!("../../tests/ma03/turn.json"))?;
    let answer = json!({"choices":[{"message":{"content":"done"},"finish_reason":"stop"}],
        "usage":{"completion_tokens":1}});
    let mut b = Session::new(Transport::Replay([answer].into()), Registry::fixed(format));
    let ids = b.tokens(&req).await?;
    assert_eq!(ids[0], 65536);
    let mut cursor = &ids[1..];
    let mut actual = Vec::new();
    while cursor != [65542] {
        let n = cursor[1] as usize;
        let words = cursor[2..2 + n]
            .iter()
            .map(|n| *n as u16)
            .collect::<Vec<_>>();
        let value: Value = serde_json::from_str(&String::from_utf16(&words)?)?;
        if cursor[0] == 65537 {
            assert_eq!(value, req["tools"]);
        } else {
            assert_eq!(
                value["role"],
                ["system", "user", "assistant", "tool"][(cursor[0] - 65538) as usize]
            );
            actual.push(value);
        }
        cursor = &cursor[2 + n..];
    }
    assert_eq!(json!(actual), req["messages"]);
    let mut body = b.prepare(&req)?.body.into_owned();
    assert_eq!(body["stop"], json!([65543]));
    body["input_ids"][2] = json!(u32::MAX);
    assert!(tokens(format, &body).is_err());
    assert_eq!(b.complete(&req).await?.text, "done");
    Ok(())
}
