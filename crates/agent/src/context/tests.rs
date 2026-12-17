use super::*;
use reduce::Candidate;

fn request(s: &State) -> Value {
    let mut messages = vec![json!({"role":"system","content":system(s)})];
    messages.extend(s.messages.to_vec());
    json!({"messages":messages,"tools":[],"max_tokens":32})
}
fn call(id: &str, name: &str) -> Value {
    json!({"id":id,"function":{"name":name,"arguments":"{}"}})
}
fn result(id: &str, name: &str, out: Value) -> Value {
    json!({"role":"tool","name":name,"tool_call_id":id,"content":out.to_string()})
}

#[test]
fn stages_follow_usable_window() {
    for (count, label) in [
        (69, "ok"),
        (70, "warn"),
        (81, "warn"),
        (82, "prepare"),
        (91, "prepare"),
        (92, "reduce"),
        (120, "reduce"),
    ] {
        assert_eq!(stage(count, 100), label);
    }
}

#[test]
fn active_pair_keeps_ids_outcome_and_middle_diagnostic() {
    let long = format!(
        "{}\nAssertionError: expected 712\n{}",
        "前".repeat(900),
        "後".repeat(900)
    );
    let state = State {
        messages: vec![
            json!({"role":"user","content":"Check again"}),
            json!({"role":"assistant","content":"","tool_calls":[call("a","run_check"),call("b","search")]}),
            result(
                "a",
                "run_check",
                json!({"passed":false,"exit":1,"tail":long,"artifact":"original"}),
            ),
            result("b", "search", json!({"preview":"data","version":"v"})),
        ].into(),
        ..State::default()
    };
    for pass in reduce::PASSES {
        let c = Candidate::build(&state, &request(&state), pass, false)
            .unwrap()
            .unwrap();
        session::validate_messages(&c.messages).unwrap();
        assert_eq!(c.messages.len(), 4);
        assert_eq!(c.messages[1], state.messages[1]);
        assert_eq!(c.messages[3], state.messages[3]);
        let out: Value = serde_json::from_str(c.messages[2]["content"].as_str().unwrap()).unwrap();
        assert_eq!(out["exit"], 1);
        assert_eq!(out["passed"], false);
        assert_eq!(out["artifact"], "original");
        assert!(out["tail"].as_str().unwrap().contains("expected 712"));
        assert_eq!(c.origins[0]["original_index"], 2);
    }
}

#[test]
fn five_cycles_preserve_media_corrections_and_open_groups() {
    let mut s = State {
        pins: vec!["no edits".into()],
        ..State::default()
    };
    let decision = "Entscheidung: Vulkan verwenden.";
    s.messages
        .push(json!({"role":"user","content":"Initial request"}));
    s.messages.push(json!({"role":"assistant","content":format!("{}\n{decision}\nNext step: check parity.\n{}", "h".repeat(1200),"l".repeat(900))}));
    for i in 0..5 {
        let correction = json!({"role":"user","content":format!("correction {i}")});
        s.messages.push(correction.clone());
        s.messages.push(json!({"role":"assistant","content":"","tool_calls":[call("a","read_range"),call("b","search")]}));
        s.messages
            .push(result("a", "read_range", json!({"error":"file missing"})));
        let snapshot = s.messages.to_vec();
        assert!(s.validate_commit().is_err());
        assert_eq!(&*s.messages, snapshot);
        s.messages
            .push(result("b", "search", json!({"preview":"nothing"})));
        s.messages
            .push(json!({"role":"assistant","content":"done"}));
        let mut req = request(&s);
        let media = json!([{"type":"image_url","image_url":{"url":"fixture"}},{"type":"text","text":correction["content"]}]);
        let user = s.messages.len() - 4;
        req["messages"][user]["content"] = media.clone();
        let c = Candidate::build(&s, &req, reduce::Pass::Minimum, true)
            .unwrap()
            .unwrap();
        assert_eq!(c.messages[1]["role"], "assistant");
        assert!(
            c.messages[1]["content"]
                .as_str()
                .unwrap()
                .contains(decision)
        );
        assert!(
            c.messages[1]["content"]
                .as_str()
                .unwrap()
                .contains("Next step: check parity.")
        );
        assert_eq!(c.messages[c.messages.len() - 2], correction);
        assert_eq!(
            c.request["messages"][c.messages.len() - 1]["content"],
            media
        );
        assert_eq!(c.request["messages"][0], req["messages"][0]);
        assert_eq!(
            c.messages.iter().filter(|m| m["role"] == "user").count(),
            i + 2
        );
        s.messages = c.messages.into();
    }
}

#[test]
fn recent_reduction_keeps_prior_groups_and_paired_results_together() -> Result<()> {
    let s = State {
        messages: vec![
            json!({"role":"user","content":"inspect"}),
            json!({"role":"assistant","content":"","tool_calls":[call("a","read_range")]}),
            result("a", "read_range", json!({"preview":"a".repeat(3000)})),
            json!({"role":"assistant","content":"","tool_calls":[call("b","search"),call("c","read_range")]}),
            result("b","search",json!({"preview":"found"})),
            result("c","read_range",json!({"preview":"c".repeat(2400)})),
            json!({"role":"assistant","content":"latest".repeat(300)}),
            json!({"role":"user","content":"continue"}),
        ].into(),
        context: json!({"origins":[{"index":2,"original_index":5,"source":3}]}),
        ..Default::default()
    };
    let pass = reduce::recent(&s.messages, 200);
    let c = Candidate::build(&s, &request(&s), pass, false)?.unwrap();
    session::validate_messages(&c.messages)?;
    assert_eq!(&c.messages[..3], &s.messages[..3]);
    assert_eq!(&c.messages[3..], &s.messages[6..]);
    assert_eq!(c.origins[0], s.context["origins"][0]);
    assert_eq!(c.removed, 1);
    Ok(())
}

#[test]
fn tight_input_preserves_completed_failure_and_recent_answer_when_possible() {
    let s = State {
        messages: vec![
            json!({"role":"user","content":"Check the path"}),
            json!({"role":"assistant","content":"The read failed."}),
            json!({"role":"user","content":"Start again"}),
            json!({"role":"assistant","content":"Older response"}),
            json!({"role":"user","content":"Next"}),
            json!({"role":"assistant","content":"Latest response"}),
            json!({"role":"user","content":"Continue"}),
        ]
        .into(),
        ..State::default()
    };
    for pass in [reduce::Pass::KeepLatest, reduce::Pass::Minimum] {
        let c = Candidate::build(&s, &request(&s), pass, false)
            .unwrap()
            .unwrap();
        assert!(c.messages.contains(&s.messages[1]));
        assert!(!c.messages.contains(&s.messages[3]));
        assert_eq!(
            c.messages.contains(&s.messages[5]),
            pass == reduce::Pass::KeepLatest
        );
    }
}

#[test]
fn prefix_replay_and_eviction_are_independent() {
    let mut s = State {
        context: json!({"last":{"cache_after":null}}),
        ..State::default()
    };
    let usage = json!({"prompt_tokens":1000,"prompt_tokens_details":{"cached_tokens":600}});
    let mut timing = json!({"prefix_n":800,"evicted_n":0,"prompt_n":400,"prompt_ms":100.0});
    observe(&mut s, &usage, &timing);
    assert_eq!(s.context["last"]["cache_after"]["replayed_prefix"], 200);
    timing["evicted_n"] = json!(2);
    observe(&mut s, &usage, &timing);
    assert_eq!(s.context["cache"]["evictions"], 2);
    assert_eq!(s.context["last"]["cache_after"]["evictions"], 0);
    let expensive = cache::estimate(&s.context["cache"], 1000, 995, 100, 2.);
    assert!(expensive.defer);
    assert_eq!(expensive.report["extra_prefill"], 895);
    assert!(!cache::estimate(&s.context["cache"], 1000, 600, 590, 2.).defer);
    assert!(!cache::estimate(&Value::Null, 1000, 995, 100, 2.).defer);
}

#[test]
fn h20_pin_changes_leave_system_prefix_intact() {
    let mut state = State::default();
    let before = system(&state);
    state.pins.push("Keep Q8".into());
    assert_eq!(before, system(&state));
}

#[test]
fn ma08_identical_previews_keep_both_call_receipts() -> Result<()> {
    let payload = json!({"artifact":hash("a".repeat(600)), "preview":"a".repeat(600)});
    let s = State {
        messages: vec![
            json!({"role":"user","content":"read both"}),
            json!({"role":"assistant","content":"","tool_calls":[call("a","read_range"),call("b","read_range")]}),
            result("a","read_range",payload.clone()),
            result("b","read_range",payload.clone())
        ].into(),
        ..Default::default()
    };
    let c = Candidate::build(&s, &request(&s), reduce::Pass::Trim, false)?.unwrap();
    session::validate_messages(&c.messages)?;
    assert_eq!(s.messages[2], c.messages[2]);
    assert_eq!(c.origins[0]["original_index"], 3);
    let shortened: Value = serde_json::from_str(c.messages[3]["content"].as_str().unwrap())?;
    assert_eq!(shortened["artifact"], payload["artifact"]);
    assert_eq!(shortened["truncated"], true);
    Ok(())
}
