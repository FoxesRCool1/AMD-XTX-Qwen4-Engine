//! The only links from the harness to local weight discovery and worker startup.
use super::*;

impl Backend {
    #[cfg(feature = "native")]
    pub fn spawn(
        args: Vec<String>,
        checkpoint: Option<(PathBuf, fs::File)>,
        worker: &mut Option<std::thread::JoinHandle<()>>,
    ) -> Result<Self> {
        let (_, router, thread) =
            server::startup::start_native(args, checkpoint).context("engine startup")?;
        *worker = Some(thread);
        Ok(Self::native(router))
    }

    pub async fn catalog(&self) -> Value {
        if self.is_replay() {
            return json!({"source":"replay","candidate":null});
        }
        // Never reveal local path components to a model.
        tokio::task::spawn_blocking(|| {
            let source = model::model_source(false);
            match model::default_model() {
                Ok(Some(path)) => json!({
                    "source":source, "candidate":path.file_name(),
                    "verified":false, "requires":"startup validation"
                }),
                Ok(None) => json!({"source":source,"candidate":null}),
                Err(_) => json!({
                    "source":source,
                    "choice":"ambiguous or incompatible candidates, set AMD_ENGINE_MODEL explicitly"
                }),
            }
        })
        .await
        .unwrap_or(Value::Null)
    }
}
