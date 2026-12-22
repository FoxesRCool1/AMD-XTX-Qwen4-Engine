//! Negative cases for request projections. No malformed input may reach the generator.
use super::*;

#[tokio::test]
async fn non_object_template_options() {
    let r = transport("ok");
    let req =
        json!({"messages":user("hi"),"thinking":{"type":"disabled"},"chat_template_kwargs":"bad"});
    for path in [MESSAGES, "/v1/messages/count_tokens", CHAT] {
        reject(&r, path, req.clone(), "chat_template_kwargs").await;
    }
}

#[tokio::test]
async fn unknown_tool_choice() {
    let r = transport("ok");
    for choice in [json!({"type":"unsupported"}), json!("none"), json!({})] {
        let mut req = tools(MESSAGES);
        req["tool_choice"] = choice;
        for path in [MESSAGES, "/v1/messages/count_tokens"] {
            reject(&r, path, req.clone(), "tool_choice").await;
        }
    }
}

#[tokio::test]
async fn unsupported_tool_types() {
    let r = transport("ok");
    for path in [MESSAGES, "/v1/messages/count_tokens", CHAT] {
        for (spec, field) in [
            (
                json!([{"type":"web_search_20250305","name":"web_search"}]),
                "tools[0].type",
            ),
            (json!([{}]), "tools[0]"),
            (json!("lookup"), "tools"),
        ] {
            let req = json!({"messages":user("hi"),"tools":spec});
            reject(&r, path, req, field).await;
        }
    }
}

#[tokio::test]
async fn exact_named_choice() {
    let r = transport("</function></tool_call>");
    for name in [" f ", "f>"] {
        let mut req = tools(CHAT);
        req["tools"][0]["function"]["name"] = json!(name);
        req["tool_choice"] = json!({"type":"function","function":{"name":name}});
        reject(&r, CHAT, req, "tool_choice").await;
        let mut req = tools(MESSAGES);
        req["tools"][0]["name"] = json!(name);
        req["tool_choice"] = json!({"type":"tool","name":name});
        reject(&r, MESSAGES, req, "tool_choice").await;
    }
}

#[tokio::test]
async fn tool_history_must_belong_to_assistant() {
    let r = transport("ok");
    let req = json!({"messages":[{"role":"user","content":"hi","tool_calls":[
        {"id":"a","type":"function","function":{"name":"f","arguments":"{}"}}
    ]}]});
    reject(&r, CHAT, req, "messages[0].tool_calls").await;
}

#[tokio::test]
async fn chat_history_requires_a_function_name() {
    let r = transport("ok");
    for (call, field) in [
        (
            json!({"id":"c","type":"function","function":{"arguments":"{}"}}),
            "function.name",
        ),
        (
            json!({"id":"c","type":"unsupported","function":{"name":"f","arguments":"{}"}}),
            "type",
        ),
    ] {
        let req = json!({"messages":[{"role":"assistant","tool_calls":[call]},{"role":"tool","tool_call_id":"c","content":"ok"}]});
        reject(&r, CHAT, req, &format!("messages[0].tool_calls[0].{field}")).await;
    }
}
