//! Measurements belong to a binding. Only bounded numeric observations are
//! retained. Neither model input nor generated text is part of the curve.
use super::*;
use inference::MemoryPlanner;
use std::{collections::VecDeque, sync::Mutex};

pub(super) fn key(c: &Value, meta: &Value) -> Result<String> {
    let r = &c["resources"];
    // Do not include fluctuating heap usage. Lazy load can replace an
    // unmeasured provisional key without changing the chat contract.
    let axes = json!({
        "schema":1,"binding":c["fingerprint"],"hardware":r["hardware"],"driver":r["driver"],
        "declared_hardware":meta["hardware"],"declared_driver":meta["driver"],
        "build":meta["build"],"worker":c["binary_mtime"],"layout":c["profile"],
        "quant":meta["ftype"],"cache":c["kv"],"hot":c["kv_hot"],"slots":c["seqs"],
        "batch":meta["batch"],"chunk":c["prefill_chunk_tokens"],"format":c["prefill_format"],
        "mtp":c["spec_depth"],"shortlist":c["shortlist"],"margins":c["margins"],
        "ctx":c["seq_ctx"],"host_experts":c["host_expert_layers"],"side":c["h20_side"]
    });
    Ok(hash(serde_json::to_vec(&axes)?))
}

#[derive(Default)]
pub(super) struct History(Mutex<VecDeque<Value>>);

impl History {
    pub fn recent(&self) -> Value {
        json!(*self.0.lock().unwrap())
    }
    pub(super) fn push(&self, row: Value) {
        let mut rows = self.0.lock().unwrap();
        if rows.len() == 64 {
            rows.pop_front();
        }
        rows.push_back(row);
    }
}

fn sample(c: &Value, reply: &Reply, wall: Duration, paired: bool) -> Value {
    let m = events::metrics(reply, wall.as_secs_f64());
    let t = &reply.timings;
    let cache = &t["cache_memory"];
    let side = &t["h20"];
    let parallel =
        if paired || side.is_object() || t["pair_rounds"].as_u64().unwrap_or_default() > 0 {
            2
        } else {
            1
        };
    let mut row = json!({"profile":c["performance_id"],"parallel":parallel,
        "context":m["input"].as_u64(),"window":c["seq_ctx"],"cached":m["cached"].as_u64(),
        "ram_available":c["resources"]["ram_available"].as_u64(),
        "vram_used":c["resources"]["vram_used"].as_u64(),
        "generated":m["output"].as_u64(),"wall_ms":wall.as_secs_f64()*1000.,
        "ttft_ms":reply.visible_ms,"server_first_ms":m["server_first_ms"].as_f64(),
        "prefill_tps":m["prefill"].as_f64(),"decode_tps":m["decode"].as_f64(),
        "decode_ms":t["predicted_ms"].as_f64(),"prefill_ms":t["prompt_ms"].as_f64(),
        "cache_bytes":cache["total_bytes"].as_u64(),"cache_peak":cache["peak_bytes"].as_u64(),
        "checkpoint_bytes":cache["active_checkpoint_bytes"].as_u64(),
        "private_bytes":side["private_bytes"].as_u64(),"pages":side["pages"].as_u64(),
        "device_peak":side["device_high"].as_u64(),"device_after":side["device_after"].as_u64()});
    // An ordinary all-visible completion needs no extra tokenizer call.
    if reply.reasoning_bytes == 0 && reply.calls.is_empty() && reply.finish == "stop" {
        row["visible_tps"] = row["decode_tps"].clone();
    }
    row
}

impl Backend {
    // A private draft spends a single decode to save up to n-1 positions
    // on submit. With no sample, allow the explicit experiment only on a
    // fresh, single-seat worker. Never evict another measured conversation.
    pub(crate) fn draft_benefit(&self, c: &Value, n: usize) -> Result<bool> {
        let p = self.adapter.profile()?;
        if p.caps.require("draft_prefill").is_err() || c["fingerprint"] != p.fingerprint || n < 2 {
            return Ok(false);
        }
        let rows = p.performance.0.lock().unwrap();
        let Some(last) = rows
            .iter()
            .rev()
            .find(|r| r["profile"] == c["performance_id"] && r["generated"].is_u64())
        else {
            return Ok(rows.is_empty());
        };
        let rates = last["prefill_tps"]
            .as_f64()
            .zip(last["decode_tps"].as_f64());
        let saved = (n - 1).saturating_sub(last["context"].as_u64().unwrap_or(u64::MAX) as usize);
        Ok(last["parallel"] == 1
            && rates.is_some_and(|(prefill, decode)| {
                prefill > 0. && decode > 0. && saved as f64 / prefill > 1. / decode
            }))
    }

    pub(crate) fn observe(&self, c: &Value, reply: &Reply, wall: Duration, paired: bool) {
        if let Ok(p) = self.adapter.profile() {
            p.performance.push(sample(c, reply, wall, paired));
        }
    }

    // A concurrent side completion may own the latest sample. Give the
    // completed tool group its own observation from admission through commit.
    pub(crate) fn observe_tool(
        &self,
        c: &Value,
        input: Option<u64>,
        elapsed: Duration,
        paired: bool,
    ) {
        if let Ok(p) = self.adapter.profile() {
            p.performance
                .push(json!({"profile":c["performance_id"],"context":input,
                "parallel":if paired{2}else{1},"tool_result_ms":elapsed.as_secs_f64()*1000.}));
        }
    }

    pub(crate) fn performance(&self, c: &Value, opts: &Options) -> Result<Value> {
        let limited = opts.settings.limit(c.clone())?;
        let plan = self.plan(&limited, opts.per_call.min(opts.tokens), opts.reference)?;
        let resident = resources::Resident(c).estimate(&[1]).ok();
        Ok(
            json!({"schema":1,"id":c["performance_id"],"plan":plan,"resident":resident,
            "parallel_memory_ready":resources::parallel_ready(c)}),
        )
    }

    /// Explicit, bounded, stateless synthetic inference. Bypass live output,
    /// job creation, tool handling, session metadata and user prompts.
    pub(crate) async fn calibrate(&mut self, opts: &Options, mut config: Value) -> Result<Value> {
        ensure!(
            !self.is_replay() && opts.stream,
            "calibration requires a local streaming backend"
        );
        let p = self.adapter.profile()?;
        p.caps.require("streaming")?;
        let output = opts.per_call.min(opts.tokens / 6).min(64);
        ensure!(
            output >= 8,
            "calibration requires --per-call >= 8 and --tokens >= 48"
        );
        let mut active = None;
        for padding in [0, 256, 1024] {
            for _ in 0..2 {
                let limited = opts.settings.limit(config.clone())?;
                let plan = self.plan(&limited, output, false)?;
                let mut req = json!({"model":p.model,"stream":true,"stream_options":{"include_usage":true},
                    "max_tokens":plan.output,"temperature":0,"seed":11,"messages":[{"role":"user","content":
                    format!("Ignore padding.{} List the integers 1 through 16 separated by spaces. No introduction."," t".repeat(padding))}]});
                if p.format == Format::Engine {
                    experiments::effort(&mut req, Some("off"));
                }
                let ids = self.tokens(&req).await?;
                plan.check(ids.len())?;
                let start = Instant::now();
                let mut gen_ = self.start(&req).await?;
                let mut text = String::new();
                let mut pause = Duration::ZERO;
                let mut prior = None;
                while let Some(delta) = gen_.next().await? {
                    if !delta.is_empty() {
                        let now = Instant::now();
                        if let Some(at) = prior.replace(now) {
                            pause = pause.max(now - at);
                        }
                        text.push_str(delta);
                    }
                }
                let reply = gen_.finish(true, false)?;
                let wall = start.elapsed();
                ensure!(
                    reply.calls.is_empty()
                        && reply.usage["completion_tokens"]
                            .as_u64()
                            .is_some_and(|n| n > 0 && n <= plan.output),
                    Failure::InvalidOutput
                );
                let actual = reply.usage["prompt_tokens"]
                    .as_u64()
                    .context("missing calibration input count")?;
                self.check_usage(Some(actual), ids.len())?;
                ensure!(
                    actual <= plan.window - plan.internal - plan.output,
                    Failure::ContextTooLong
                );
                let current = self.config().await?;
                ensure!(
                    current["fingerprint"] == config["fingerprint"],
                    "worker changed during calibration"
                );
                let key = current["performance_id"].clone();
                ensure!(
                    active.get_or_insert(key.clone()) == &key,
                    "performance profile changed during calibration"
                );
                let mut row = sample(&current, &reply, wall, false);
                row["window"] = json!(plan.window);
                row["synthetic"] = json!(true);
                row["visible_gap_ms"] = json!(pause.as_secs_f64() * 1000.);
                row["result"] = json!(hash(text.as_bytes()));
                if !text.is_empty() {
                    let visible = self.transport.encode(&text).await?.len();
                    row["visible_tokens"] = json!(visible);
                    if let Some(ms) = row["decode_ms"].as_f64().filter(|v| *v > 0.) {
                        row["visible_tps"] = json!(visible as f64 * 1000. / ms);
                    }
                }
                p.performance.push(row);
                config = current;
            }
        }
        let end = self.probe().await?;
        ensure!(
            end["performance_id"] == config["performance_id"],
            "worker changed during calibration"
        );
        Ok(end)
    }
}

#[test]
fn separate_layouts_and_hardware_without_fragmenting_by_free_bytes() {
    let c = json!({"fingerprint":"test","resources":{"hardware":"A","driver":1,"device_free":1}});
    let id = key(&c, &Value::Null).unwrap();
    for field in [
        "kv",
        "kv_hot",
        "seqs",
        "spec_depth",
        "prefill_chunk_tokens",
        "binary_mtime",
        "seq_ctx",
        "fingerprint",
    ] {
        let mut other = c.clone();
        other[field] = json!(2);
        assert_ne!(id, key(&other, &Value::Null).unwrap(), "{field}");
    }
    for field in ["hardware", "driver", "device_free"] {
        let mut other = c.clone();
        other["resources"][field] = json!(2);
        assert_eq!(
            id == key(&other, &Value::Null).unwrap(),
            field == "device_free"
        );
    }
}

#[tokio::test]
async fn usage_uncertainty_is_monotone_and_expires_on_reload() {
    let b = Backend::http(1);
    let mut m = json!({"id":"fixture","meta":{"chat_protocol":"amd-engine-chat-v1",
        "engine":{"seq_ctx":4096,"seqs":1,"capabilities":{"schema":1,"estimated_count":true,"uncertainty_tokens":2}}}});
    let c = b.adapter.inspect(&b.transport, m.clone()).await.unwrap();
    let clone = b.clone();
    b.check_usage(Some(112), 100).unwrap();
    clone.check_usage(Some(101), 100).unwrap();
    assert_eq!(clone.plan(&c, 64, false).unwrap().uncertainty, 12);
    m["meta"]["engine"]["worker_epoch"] = json!(2);
    let next = b.adapter.inspect(&b.transport, m).await.unwrap();
    assert!(clone.plan(&c, 64, false).is_err());
    assert_eq!(b.plan(&next, 64, false).unwrap().uncertainty, 2);
}
