//! The compatibility path sends the original structured request, as in B.
//! Both paths share the capability and authorization checks in adapter.rs.
use super::*;
use std::borrow::Cow;

#[derive(Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Render {
    #[default]
    Adapter,
    Legacy,
    Shadow,
}

impl std::str::FromStr for Render {
    type Err = anyhow::Error;
    fn from_str(name: &str) -> Result<Self> {
        Ok(match name {
            "adapter" => Self::Adapter,
            "legacy" => Self::Legacy,
            "shadow" => Self::Shadow,
            _ => bail!("choose --render adapter, legacy or shadow"),
        })
    }
}

impl Render {
    pub(super) fn check(self, format: Format) -> Result<()> {
        ensure!(
            self == Self::Adapter || format == Format::Engine,
            Failure::InvalidTemplate.diagnostic(
                "legacy and shadow rendering require the engine protocol. Use --render adapter for text chat"
            )
        );
        Ok(())
    }

    pub(super) fn engine<'a>(
        self,
        original: &'a Value,
        prepare: impl FnOnce() -> Result<Cow<'a, Value>>,
    ) -> Result<Cow<'a, Value>> {
        match self {
            Self::Adapter => prepare(),
            Self::Legacy => Ok(Cow::Borrowed(original)),
            Self::Shadow => {
                // Both paths use the same server template. Compare its entire
                // input locally. Only the original crosses the wire.
                let candidate = prepare()?;
                ensure!(
                    serde_json::to_vec(original)? == serde_json::to_vec(&candidate)?,
                    Failure::InvalidTemplate
                        .diagnostic("shadow rendering differs from legacy. Request withheld")
                );
                Ok(Cow::Borrowed(original))
            }
        }
    }
}

impl Backend {
    pub fn adapter_id(&self) -> &'static str {
        self.adapter.id()
    }
    pub fn rendering(&self) -> Render {
        self.adapter.render
    }
    pub fn set_rendering(&mut self, mode: Render) {
        self.adapter.render = mode;
    }
}

#[test]
fn ma11_shadow_withholds_changed_roles_and_legacy_bypasses_projection() {
    let old = json!({"messages":[{"role":"system","content":"private"}]});
    let changed = json!({"messages":[{"role":"user","content":"private"}]});
    let err = Render::Shadow
        .engine(&old, || Ok(Cow::Borrowed(&changed)))
        .unwrap_err();
    assert_eq!(Failure::classify(&err), Some(Failure::InvalidTemplate));
    assert!(!err.to_string().contains("private"));
    assert_eq!(
        *Render::Legacy.engine(&old, || unreachable!()).unwrap(),
        old
    );
}
