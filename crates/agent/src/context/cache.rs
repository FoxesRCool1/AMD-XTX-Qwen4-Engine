//! A template comparison describes changed input. Only the server can say
//! which prefix it found, what was reused and whether anything was evicted.
use super::*;

pub(super) fn compatible<'a>(s: &'a State, config: &Value) -> &'a Value {
    match (&s.binding, config["fingerprint"].as_str()) {
        (Some(old), Some(new)) if old == new && !new.is_empty() => &s.context["cache"],
        _ => &Value::Null,
    }
}

#[test]
fn old_cache_cost_requires_a_confirmed_binding() {
    let mut s = State {
        context: json!({"cache":{"cached":900}}),
        ..Default::default()
    };
    assert!(compatible(&s, &Value::Null).is_null());
    s.binding = Some("previous".to_owned());
    assert_eq!(
        compatible(&s, &json!({"fingerprint":"previous"}))["cached"],
        900
    );
    assert!(compatible(&s, &json!({"fingerprint":"replacement"})).is_null());
    assert!(compatible(&s, &Value::Null).is_null());
}

pub fn observe(s: &mut State, usage: &Value, timings: &Value) {
    let details = &usage["prompt_tokens_details"];
    let Some(cached) = details["cached_tokens"].as_u64() else {
        return;
    };
    let matched = timings["prefix_n"].as_u64();
    let replayed = matched.and_then(|n| n.checked_sub(cached));
    let restored = timings["cache_events"]
        .as_array()
        .and_then(|events| events.iter().find(|event| event["kind"] == "restore"));
    let observation = json!({
        "resume":timings["resume"],"restore":restored, "park_refused":timings["park_refused"],
        "total_bytes":timings["cache_memory"]["total_bytes"], "peak_bytes":timings["cache_memory"]["peak_bytes"],
        "checkpoint":timings["native_checkpoint"],
        "input":usage["prompt_tokens"], "cached":cached, "prefix":matched,
        "replayed_prefix":replayed, "evictions":timings["evicted_n"],
        "thinned":timings["thinned_n"], "fresh":timings["prompt_n"],
        "prefill_ms":timings["prompt_ms"], "image_tokens":details["image_tokens"]
    });
    if s.context["last"].is_object() && s.context["last"]["cache_after"].is_null() {
        s.context["last"]["cache_after"] = observation.clone();
    }
    s.context["cache"] = observation;
}

pub struct Cost {
    pub report: Value,
    pub defer: bool,
}

pub fn warm_input(last: &Value, old: usize) -> usize {
    if last["cached"].as_u64().unwrap_or_default() > 0 {
        old.min(last["input"].as_u64().unwrap_or_default() as usize)
    } else {
        0
    }
}

pub fn estimate(last: &Value, old: usize, new: usize, prefix: usize, elapsed_ms: f64) -> Cost {
    // Compare the estimated extra fresh tokens with one future full
    // re-prefill of the saved text. A warm cache is never assumed to exist
    // without an observed hit. This is a heuristic, not a latency prediction.
    let warm = warm_input(last, old);
    let extra = (new - prefix.min(warm)).saturating_sub(old - warm);
    let saved = old - new;
    let per_token = last["fresh"]
        .as_f64()
        .zip(last["prefill_ms"].as_f64())
        .filter(|&(tokens, ms)| tokens > 0. && ms > 0.)
        .map(|(tokens, ms)| ms / tokens);
    let rebuild = per_token.map(|ms| extra as f64 * ms);
    let saving = per_token.map(|ms| saved as f64 * ms);
    let break_even = rebuild
        .zip(saving)
        .map(|(cost, gain)| (cost + elapsed_ms) / gain);
    let defer = warm > 0 && break_even.map_or(extra > saved, |n| n > 1.);
    Cost {
        defer,
        report: json!({"estimated":true, "warm_input":warm,"extra_prefill":extra,
        "saved_tokens":saved,"rebuild_ms":rebuild,"saved_per_full_replay_ms":saving,
        "break_even_full_replays":break_even}),
    }
}

#[test]
fn consumed_restores_are_not_evictions_or_durable_hits() {
    let mut s = State {
        context: json!({}),
        ..State::default()
    };
    let usage = json!({"prompt_tokens":4200,"prompt_tokens_details":{"cached_tokens":4000}});
    let mut timings = json!({"prefix_n":4100,"resume":"parked","evicted_n":0,
        "cache_events":[{"kind":"park"},{"kind":"restore","retained":false,"reused":4000}],
        "cache_memory":{"peak_bytes":200,"total_bytes":150}});
    observe(&mut s, &usage, &timings);
    let sample = &s.context["cache"];
    assert_eq!(sample["restore"]["retained"], false);
    assert_eq!(sample["peak_bytes"], 200);
    assert_eq!(sample["evictions"], 0);
    assert_eq!(sample["replayed_prefix"], 100);
    assert!(sample["checkpoint"].is_null());
    timings["cache_events"] = json!([]);
    timings["native_checkpoint"] = json!({"load":"hit","tokens":4000});
    timings["resume"] = json!("live");
    observe(&mut s, &usage, &timings);
    assert!(s.context["cache"]["restore"].is_null());
    assert_eq!(s.context["cache"]["checkpoint"]["load"], "hit");
}
