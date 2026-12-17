//! Admission for the rendered prompt. Internal positions are absent from
//! prompt usage. Estimation error also counts against a separate input cap.
use super::*;
use inference::Failure;

pub const WINDOWS_KI: [u64; 5] = [16, 32, 64, 128, 256];
pub const MAX_OUTPUT: u64 = 262_144;
const LEGACY_MARGIN: u64 = 1536;

pub fn windows() -> impl DoubleEndedIterator<Item = u64> {
    WINDOWS_KI.into_iter().map(|n| n * 1024)
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Plan {
    pub window: u64,
    pub output: u64,
    pub internal: u64,
    pub uncertainty: u64,
    pub reserve: u64,
    pub usable: usize,
}

impl Plan {
    pub fn new(c: &Value, requested: u64, reference: bool, observed: u64) -> Result<Self> {
        let window = c["seq_ctx"].as_u64().context("missing seq_ctx")?;
        let limits = &c["limits"];
        let internal = limits["internal_positions"].as_u64().unwrap_or_default();
        // Older engine listings never declared internal positions. Retain
        // their margin, bounded for small workers, until the backend opts in.
        let fallback = if !reference && (limits["legacy_margin"] == true || c["estimated"] == true)
        {
            LEGACY_MARGIN.min(window / 4)
        } else {
            0
        };
        let uncertainty = observed.max(limits["uncertainty_tokens"].as_u64().unwrap_or(fallback));
        let input = limits["max_input_tokens"].as_u64().unwrap_or(window);
        let max = limits["max_output_tokens"].as_u64().unwrap_or(MAX_OUTPUT);
        let room = window.saturating_sub(internal).saturating_sub(uncertainty);
        if room <= 1 || input <= uncertainty || requested == 0 {
            return Err(Failure::ContextTooLong.diagnostic(format!(
                "no input room in {window} positions with {internal} internal and {uncertainty} uncertain tokens"
            )));
        }
        // The per-call setting is a ceiling. On a smaller worker leave at
        // least half of its available positions for input by default.
        let output = requested.min(max).min(MAX_OUTPUT);
        let output = if output >= room { room / 2 } else { output };
        let reserve = output + internal + uncertainty;
        let usable = usize::try_from((window - reserve).min(input - uncertainty))?;
        Ok(Self {
            window,
            output,
            internal,
            uncertainty,
            reserve,
            usable,
        })
    }

    pub fn check(&self, count: usize) -> Result<()> {
        if count > self.usable {
            let missing = count - self.usable;
            let unit = if missing == 1 { "token" } else { "tokens" };
            return Err(Failure::ContextTooLong.diagnostic(format!(
                "protected context too large: {count} tokens, {} available, short by {missing} {unit}. Split task or reduce output budget",
                self.usable)));
        }
        Ok(())
    }
}

#[test]
fn admission_vectors() {
    assert_eq!(
        windows().collect::<Vec<_>>(),
        [16384, 32768, 65536, 131072, 262144]
    );
    let c = json!({"seq_ctx":131072,"estimated":true});
    assert_eq!(Plan::new(&c, 8192, false, 0).unwrap().reserve, 9728);
    assert_eq!(Plan::new(&c, 8192, true, 0).unwrap().reserve, 8192);
    assert!(Plan::new(&c, 8192, false, u64::MAX).is_err());
    let controls = crate::control::native::capabilities();
    assert_eq!(controls["session"]["output"], json!([1, 262144]));
    assert_eq!(
        controls["session"]["context_ki"],
        json!([16, 32, 64, 128, 256])
    );
}

#[test]
fn all_windows_respect_independent_caps() {
    for window in 1..=10000u64 {
        let c = json!({"seq_ctx":window,"limits":{"max_input_tokens":2500,"max_output_tokens":400,
            "internal_positions":7,"uncertainty_tokens":3}});
        let plan = Plan::new(&c, 8192, false, 5);
        if window < 14 {
            assert!(plan.is_err());
            continue;
        }
        let p = plan.unwrap();
        assert!((1..=400).contains(&p.output));
        assert_eq!(p.usable as u64, (2500.min(window - 7 - p.output)) - 5);
        assert!(p.check(p.usable).is_ok());
        assert_eq!(
            Failure::classify(&p.check(p.usable + 1).unwrap_err()),
            Some(Failure::ContextTooLong)
        );
    }
}
