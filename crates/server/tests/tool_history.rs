//! Cached and full preparation must agree as tool histories grow and change.
use serde_json::{Value, json};
use server::api::{App, prepare};
use std::sync::Arc;

fn verify(app: &App, req: &Value) {
    let mut cached = prepare(app, req).unwrap();
    let mut full = req.clone();
    full["cache_prompt"] = json!(false);
    let expected = prepare(app, &full).unwrap();
    assert!(cached.prompt == expected.prompt);
    assert!(cached.ids == expected.ids);
    assert!(expected.spans.is_none());
    // Native prompts encode protocol and literal segments separately.
    if req["chat_template_kwargs"]["native_qwen4"] != true {
        assert!(expected.ids == app.tok.encode(&expected.prompt, true));
    }
    if let Some(p) = cached.spans.take() {
        p.commit();
    }
}

#[test]
fn growing_tool_history() {
    let Some(path) = model::gguf::locate::model() else {
        return eprintln!("tool history test skipped, model absent");
    };
    let m = model::gguf::Model::open(path).unwrap();
    let (tx, _rx) = std::sync::mpsc::channel();
    let app = App::new(&m, 131072, tx, Arc::default()).unwrap();
    for native in [false, true] {
        for growing in [false, true] {
            let before = app.prompt_span_counts().unwrap().0;
            let mut req = json!({
                "chat_template_kwargs": {"native_qwen4": native},
                "tools": [
                    {"type":"function", "function":{"name":"read_file"}},
                    {"type":"function", "function":{"name":"list_files"}}
                ],
                "messages": [
                    {"role":"system", "content":"Review source."},
                    {"role":"user", "content":"Find changes."}
                ]
            });
            for turn in 1..=100 {
                let id = format!("call_{turn}");
                let rows = if growing { turn + 8 } else { 8 };
                let msgs = req["messages"].as_array_mut().unwrap();
                msgs.push(json!({
                    "role":"assistant",
                    "tool_calls":[{
                        "id":id, "type":"function",
                        "function":{"name":"read_file", "arguments":{"file":format!("source{turn}.rs")}}
                    }]
                }));
                msgs.push(json!({
                    "role":"tool", "tool_call_id":id,
                    "content":"let msg = \"Grüße 文\";\r\n".repeat(rows)
                }));
                verify(&app, &req);
            }
            assert!(
                app.prompt_span_counts().unwrap().0 > before,
                "no cache hits"
            );
            req["messages"][0]["content"] = json!("New system rule.");
            verify(&app, &req);
            req["messages"][1]["content"] = json!("Edit the old prompt.");
            req["tools"].as_array_mut().unwrap().reverse();
            verify(&app, &req);
            req["messages"].as_array_mut().unwrap().pop();
            // Implicit assistant continuation must reject the dangling tool call.
            for cache in [true, false] {
                req["cache_prompt"] = json!(cache);
                assert!(prepare(&app, &req).is_err());
            }
            req["cache_prompt"] = json!(true);
            req["messages"] = json!([{"role":"user","content":"Condensed history."}]);
            verify(&app, &req);
            req["messages"]
                .as_array_mut()
                .unwrap()
                .push(json!({"role":"assistant","content":"Prefix"}));
            req["continue_final_message"] = json!(true);
            req["add_generation_prompt"] = json!(false);
            verify(&app, &req);
        }
    }
}
