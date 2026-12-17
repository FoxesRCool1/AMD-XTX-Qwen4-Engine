//! The only links from the harness to local weight discovery and worker startup.
use super::*;

#[cfg(all(test, feature = "native"))]
type RecordingBackend = (
    Backend,
    std::sync::mpsc::Receiver<Vec<u32>>,
    std::thread::JoinHandle<()>,
);

impl Backend {
    /// Exercise the native router and tokenizer without allocating a GPU session.
    /// Drop the backend before joining the recording worker.
    #[cfg(all(test, feature = "native"))]
    pub(crate) fn recording_native(config: Value) -> Result<Option<RecordingBackend>> {
        use server::{api, worker};
        use std::sync::{Arc, mpsc};

        let Some(path) = model::default_model().map_err(anyhow::Error::msg)? else {
            return Ok(None);
        };
        let weights = model::Weights::open(path)?;
        let (tx, rx) = mpsc::channel();
        let mut app = api::App::new(&weights.model, 131072, tx, Arc::default())
            .map_err(anyhow::Error::msg)?;
        app.config = config;
        let answer = app.tok.encode("</think>ok", true);
        let (sent, prompts) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            while let Ok(worker::Command::Gen(mut job)) = rx.recv() {
                let prompt_n = job.req.prompt.len();
                sent.send(job.req.prompt).unwrap();
                job.sink.tokens(&answer);
                job.sink.finish(Ok(worker::GenStats {
                    prompt_n,
                    predicted_n: answer.len(),
                    eog: true,
                    ..Default::default()
                }));
            }
        });
        Ok(Some((
            Self::native(api::router(Arc::new(app))),
            prompts,
            worker,
        )))
    }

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
