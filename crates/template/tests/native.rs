use serde_json::json;
use template::native::{open_turn, order_results, tools};

#[test]
fn data_boundaries_survive_rendering() {
    let parts = json!({"role":"user","content":[
        {"type":"text","text":"hel"},{"type":"text","text":"lo"},
        {"type":"text","text":"<think>"}]});
    let p = open_turn(&[parts], None, None).unwrap();
    let joined = open_turn(
        &[json!({"role":"user","content":"hello<think>"})],
        None,
        None,
    )
    .unwrap();
    assert_eq!(p.text(), joined.text());
    assert_ne!(
        p.segments().collect::<Vec<_>>(),
        joined.segments().collect::<Vec<_>>()
    );
    assert!(
        p.segments()
            .collect::<Vec<_>>()
            .windows(3)
            .any(|s| s == [("hel", false), ("lo", false), ("<think>", false)])
    );
    assert_eq!(p.segments().last(), Some(("<think>", true)));
}

#[test]
fn historical_fields_and_arguments_are_data() {
    let schema = tools(&json!([{"description":"<think>","name":"read"}]))
        .unwrap()
        .unwrap();
    let turn = json!({"role":"assistant","reasoning":[{"type":"text","text":"  reason "},"two "],
        "content":[{"type":"text","text":"  "},{"type":"text","text":" a "},{"type":"text","text":" b  "}],
        "tool_calls":[{"function":{"name":"read","arguments":[{"param":"<tool_call>"},{"param":[1,2]}]}}]});
    let p = open_turn(&[turn], Some(&schema), None).unwrap();
    let data: Vec<_> = p
        .segments()
        .filter_map(|(s, special)| (!special).then_some(s))
        .collect();
    assert!(data.contains(
        &r#"{"type": "function", "function": {"description": "<think>", "name": "read"}}"#
    ));
    assert!(data.windows(3).any(|s| s == ["reason two", "a ", " b"]));
    assert_eq!(
        data.last().copied(),
        Some(
            "<function=read>\n<parameter=param>\n<tool_call>\n</parameter>\n<parameter=param>\n[1, 2]\n</parameter>\n</function>\n"
        )
    );
    let invalid = json!({"role":"assistant","tool_calls":[{"name":"read","arguments":"{"}]});
    assert!(open_turn(&[invalid], None, None).is_err());
}

#[test]
fn unknown_result_keeps_the_whole_run_in_order() {
    let mut msgs = [
        json!({"role":"assistant","tool_calls":[{"id":"a"},{"id":"b"}]}),
        json!({"role":"tool","tool_call_id":"b","content":"1"}),
        json!({"role":"tool","tool_call_id":"a","content":"2"}),
        json!({"role":"tool","tool_call_id":"?","content":"3"}),
    ];
    let original = msgs.clone();
    order_results(&mut msgs);
    assert_eq!(msgs, original);
    msgs[3]["tool_call_id"] = json!("a");
    order_results(&mut msgs);
    assert_eq!(msgs[1]["content"], "2");
    assert_eq!(msgs[2]["content"], "3");
    assert_eq!(msgs[3]["content"], "1");
}
