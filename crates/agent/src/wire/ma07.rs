use super::*;

fn frame(delta: Value, finish: Value) -> String {
    format!(
        "data: {}\r\n\r\n",
        json!({"choices":[{"delta":delta,"finish_reason":finish}]})
    )
}
fn end() -> &'static str {
    "data: {\"usage\":{\"completion_tokens\":3},\"choices\":[]}\n\ndata: [DONE]\n\n"
}
fn whole(message: Value, reason: &str) -> Result<Reply> {
    let value = json!({"choices":[{"message":message,"finish_reason":reason}],"usage":{"completion_tokens":3}});
    let mut d = Decoder::new(false, Some("fixture"));
    d.push(value.to_string().as_bytes(), false, 0)?;
    d.finish(false, false)
}
fn stream(chunks: impl IntoIterator<Item = impl AsRef<[u8]>>) -> Result<Reply> {
    let mut d = Decoder::new(false, Some("fixture"));
    for chunk in chunks {
        d.push(chunk.as_ref(), true, 0)?;
    }
    d.finish(true, false)
}
fn business(r: Reply) -> Value {
    json!([
        r.generation,
        r.text,
        r.reasoning_bytes,
        r.calls,
        r.usage,
        r.finish
    ])
}
#[test]
fn m09_all_utf8_sse_and_stop_cuts() {
    let message = json!({"content":"ä😀日本","reasoning_content":"xyz"});
    let raw = frame(message.clone(), json!("stop")) + end();
    let expected = business(whole(message, "stop").unwrap());
    for i in 0..=raw.len() {
        let (a, b) = raw.as_bytes().split_at(i);
        assert_eq!(business(stream([a, b]).unwrap()), expected, "split {i}");
    }
    assert_eq!(
        business(stream(raw.as_bytes().chunks(1)).unwrap()),
        expected
    );
}

#[test]
fn m10_only_one_terminal_even_on_cancel_or_fault() {
    let text = frame(json!({"content":"ok"}), json!("stop"));
    let empty = frame(json!({}), Value::Null);
    let valid = format!(": ping\n\n{empty}{text}{}", end());
    assert_eq!(stream([&valid]).unwrap().text, "ok");
    for invalid in [
        empty,
        text.clone(),
        format!("{text}{text}{}", end()),
        format!("{valid}data: [DONE]\n\n"),
        format!("{valid}{text}"),
        format!(
            "{}{}",
            frame(json!({"content":"ok"}), json!("tool_calls")),
            end()
        ),
    ] {
        assert!(stream([invalid]).is_err());
    }
    for (event, state) in [
        (Event::Cancelled, output::State::Cancelled),
        (Event::Error, output::State::Failed),
    ] {
        let mut d = Decoder::default();
        d.push(valid.as_bytes(), true, 0).unwrap();
        d.output.apply(event).unwrap();
        assert!(d.output.apply(Event::End).is_err());
        assert_eq!(d.output.state, state);
        assert!(d.finish(true, false).is_err());
    }
    let mut d = Decoder::default();
    assert!(d.push(b"data: invalid\n", true, 0).is_err());
    assert!(d.push(valid.as_bytes(), true, 0).is_err());
    assert!(d.finish(true, false).is_err());
}

fn call(id: &str, path: &str) -> Value {
    json!({"id":id,"function":{"name":"read_range","arguments":json!({"path":path}).to_string()}})
}
#[test]
fn m11_two_calls_interleaved_and_scoped() {
    let calls = [call("a", "ä.py"), call("b", "b.py")];
    let expected = whole(json!({"tool_calls":calls}), "tool_calls").unwrap();
    let mut raw = String::new();
    for (i, mut c) in calls.clone().into_iter().enumerate().rev() {
        c["index"] = json!(i);
        c["function"]["arguments"] = json!("{");
        raw += &frame(json!({"tool_calls":[c]}), Value::Null);
    }
    for (i, c) in calls.iter().enumerate() {
        let rest = &c["function"]["arguments"].as_str().unwrap()[1..];
        raw += &frame(
            json!({"tool_calls":[{"index":i,"function":{"arguments":rest}}]}),
            Value::Null,
        );
    }
    raw += &frame(json!({}), json!("tool_calls"));
    raw += end();
    assert_eq!(
        business(stream(raw.as_bytes().chunks(1)).unwrap()),
        business(expected)
    );
    assert!(whole(json!({"tool_calls":[calls[0],calls[0]]}), "tool_calls").is_err());
    let changed = raw.replacen("\"id\":\"b\"", "\"id\":\"a\"", 1);
    assert!(stream([changed]).is_err());
    let mut d = Decoder::default();
    let first = frame(
        json!({"tool_calls":[{"index":0,"id":"a","function":{"name":"x"}}]}),
        Value::Null,
    );
    d.push(first.as_bytes(), true, 0).unwrap();
    assert!(
        d.push(first.replace("\"a\"", "\"b\"").as_bytes(), true, 0)
            .is_err()
    );
}

#[test]
fn m12_malformed_duplicate_and_bounded() {
    for args in [
        "{",
        "[]",
        r#"{"a":{"b":1,"\u0062":2}}"#,
        &format!("{}0{}", "[".repeat(65), "]".repeat(65)),
        &" ".repeat((1 << 20) + 1),
    ] {
        let c = json!({"id":"one","function":{"name":"read_range","arguments":args}});
        assert!(whole(json!({"tool_calls":[c]}), "tool_calls").is_err());
        let c = Call {
            id: "one".into(),
            name: "read_range".into(),
            arguments: args.into(),
        };
        assert!(
            tools::Policy::default()
                .validate(&session::State::default(), &c)
                .is_err()
        );
    }
    assert!(parse(br#"{"choices":[],"choices":[]}"#).is_err());
    let mut d = Decoder::default();
    d.push(&vec![0; 16 << 20], false, 0).unwrap();
    assert!(d.push(&[0], false, 0).is_err());
    assert_eq!(d.buf.len(), 16 << 20);
}

#[test]
fn m13_prose_quotes_and_thinking_never_make_calls() {
    let example = r#"<tool_call>{"name":"run_check","arguments":{}}</tool_call>"#;
    let message = json!({"content":format!("> {example}\n```json\n{}\n```",call("a","b")),"reasoning_content":example});
    for r in [
        whole(message.clone(), "stop").unwrap(),
        stream([frame(message.clone(), json!("stop")) + end()]).unwrap(),
    ] {
        assert_eq!(r.text, message["content"]);
        assert_eq!(r.reasoning_bytes, example.len());
        assert!(r.calls.is_empty());
    }
    for role in ["tool", "user", "system"] {
        assert!(
            whole(
                json!({"role":role,"tool_calls":[call("a","b")]}),
                "tool_calls"
            )
            .is_err()
        );
    }
}
#[test]
fn m14_mandatory_rules_survive_lossy_projection() {
    let schema = json!({"type":"object","properties":{"floor":{"type":"integer","minimum":1}},"required":["floor"]});
    let weak = json!({"type":"object","properties":{"floor":{"type":"integer"}}});
    for a in [json!({}), json!({"floor":0})] {
        assert!(tools::schema::mcp_input(&weak, &a).is_ok());
        assert!(tools::schema::mcp_input(&schema, &a).is_err());
    }
    assert!(tools::schema::mcp_input(&schema, &json!({"floor":1})).is_ok());
    let missing = json!({"type":"object","required":["floor"]});
    assert!(tools::schema::contract(&missing).is_err());
    let pattern = json!({"type":"object","properties":{"x":{"pattern":"."}}});
    assert!(tools::schema::contract(&pattern).is_err());
}
#[test]
fn m15_mcp_unknown_or_colliding() {
    let policy = tools::Policy::default();
    let c = Call {
        id: "a".into(),
        name: "mcp__house__meter".into(),
        arguments: "{}".into(),
    };
    assert!(policy.validate(&session::State::default(), &c).is_err());
    let t = json!({"type":"function","function":{"name":c.name,"parameters":{"type":"object"}}});
    assert!(tools::schema::projection(&[t.clone(), t]).is_err());
}

// Independent recognizer for a single text choice. Each trial checks the
// prefix status and the complete exchange under seeded byte fragmentation.
#[test]
fn seeded_transitions() {
    let data = [
        ": ping\r\n".into(),
        frame(json!({}), Value::Null),
        frame(json!({"content":"😀"}), Value::Null),
        frame(json!({}), json!("stop")),
        "data: {\"choices\":[],\"usage\":{\"completion_tokens\":3}}\n".into(),
        "data: [DONE]\n".into(),
        "data: {\n".into(),
    ];
    let mut seed = 22u64;
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (seed >> 32) as usize
    };
    let mut transitions = 0;
    while transitions < 10000 {
        let mut d = Decoder::default();
        let (mut text, mut finish, mut usage, mut done, mut bad) = (0, false, false, false, false);
        let mut trace = vec![];
        for _ in 0..10 {
            let i = next() % data.len();
            trace.push(i);
            match i {
                0 => {}
                _ if done => bad = true,
                4 => usage = true,
                5 => done = true,
                _ if finish => bad = true,
                1 => {}
                2 => text += 1,
                3 => finish = true,
                _ => bad = true,
            }
            transitions += 1;
            let mut bytes = data[i].as_bytes();
            let mut error = false;
            while !bytes.is_empty() {
                let n = (1 + next() % 21).min(bytes.len());
                if d.push(&bytes[..n], true, 0).is_err() {
                    error = true;
                    break;
                }
                bytes = &bytes[n..];
            }
            assert_eq!(error, bad, "{trace:?}");
            if bad {
                break;
            }
            assert_eq!(d.text(), "😀".repeat(text));
        }
        assert_eq!(
            d.finish(true, false).is_ok(),
            !bad && done && finish && usage && text > 0,
            "{trace:?}"
        );
    }
}
