//! Per-writer monotonic spans. Keep clocks out of the replayable state, prompt,
//! event numbering and the transaction that publishes a completed revision.
use super::*;

#[derive(Default)]
pub(crate) struct Round {
    start: Option<Instant>,
    request: Option<i64>,
    round: u64,
    pub store: Duration,
    pub template: Duration,
    tool: Duration,
    in_tool: Option<(Instant, Duration)>,
    sent: Option<Instant>,
    copy: Duration,
    transport: Duration,
    server: Option<[f64; 3]>,
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.
}

impl Round {
    pub fn begin_tool(&mut self) {
        self.in_tool = Some((Instant::now(), self.store));
    }

    pub fn end_tool(&mut self) {
        if let Some((start, prior)) = self.in_tool.take() {
            self.tool += start.elapsed().saturating_sub(self.store - prior);
        }
    }

    pub fn requested(&self) -> bool {
        self.request.is_some()
    }

    pub fn sent(&mut self, seq: i64) {
        self.sent = Some(Instant::now());
        self.request = Some(seq);
    }

    // If cancellation drops the future mid-call, close the span before
    // recording the interruption. The model split is unavailable then.
    pub fn stop_waiting(&mut self, timings: &Value) {
        self.end_tool();
        if let Some(start) = self.sent.take() {
            self.received(start.elapsed(), timings);
        }
    }

    fn received(&mut self, elapsed: Duration, timings: &Value) {
        self.transport = elapsed;
        if let [Some(queue), Some(prefill), Some(decode)] =
            ["queue_ms", "prompt_ms", "predicted_ms"].map(|k| timings[k].as_f64())
            && queue.min(prefill).min(decode) >= 0.
            && queue + prefill + decode <= ms(elapsed)
        {
            self.server = Some([queue, prefill, decode]);
        }
    }

    fn report(&self, wall: Duration) -> Value {
        // Template admission and tool execution can both save events. The
        // callers subtract nested saves. Check copy is inside tool time.
        let other = wall.saturating_sub(self.store + self.template + self.tool + self.transport);
        let [queue, prefill, decode] = self.server.unwrap_or_default();
        json!({
            "round":self.round, "wall_ms":ms(wall), "server_timed":self.server.is_some(),
            "ms":{
                "template_tokenize":ms(self.template), "store":ms(self.store),
                "check_copy":ms(self.copy), "tool":ms(self.tool.saturating_sub(self.copy)),
                "queue":queue, "prefill":prefill, "decode":decode,
                "transport":(ms(self.transport) - (queue + prefill + decode)).max(0.),
                "other":ms(other)
            }
        })
    }
}

impl Store {
    pub(crate) fn begin_round(&mut self, round: u64) {
        self.finish_round();
        self.staging.copy = Duration::ZERO;
        self.timing = Round {
            start: Some(Instant::now()),
            round,
            ..Default::default()
        };
    }

    pub(crate) fn finish_round(&mut self) {
        let mut t = std::mem::take(&mut self.timing);
        t.stop_waiting(&Value::Null);
        t.copy = self.staging.copy;
        if let (Some(start), Some(seq)) = (t.start, t.request) {
            let row = t.report(start.elapsed());
            // A telemetry failure must never turn a committed effect into
            // an interrupted turn. Readers check coverage against requests.
            if let Err(e) = self.db.execute(
                "insert into round_timings(seq,data) values(?,?)",
                params![seq, row.to_string()],
            ) {
                eprintln!("agent: round timing unavailable: {e}");
            }
        }
    }
}

#[test]
fn nested_spans_and_untrusted_server_clocks() {
    let mut t = Round {
        store: Duration::from_millis(5),
        tool: Duration::from_millis(8),
        copy: Duration::from_millis(3),
        ..Default::default()
    };
    let report = json!({"queue_ms":1, "prompt_ms":2, "predicted_ms":4});
    t.received(Duration::from_millis(10), &report);
    let r = t.report(Duration::from_millis(25));
    assert_eq!(r["ms"]["tool"], 5.);
    assert_eq!(r["ms"]["transport"], 3.);
    assert_eq!(r["ms"]["other"], 2.);
    assert_eq!(r["ms"]["prefill"], 2.);
    let mut t = Round::default();
    t.received(Duration::from_millis(6), &report);
    let r = t.report(Duration::from_millis(7));
    assert_eq!(r["server_timed"], false);
    assert_eq!(r["ms"]["transport"], 6.);
}
