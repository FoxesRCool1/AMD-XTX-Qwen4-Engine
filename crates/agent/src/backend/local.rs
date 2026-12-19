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
        #[cfg(feature = "probe4")]
        if checkpoint.is_none() && std::env::var("CRIMSON_PROBE4").as_deref() == Ok("shadow") {
            let (app, thread) = server::startup::start_probe_lab(args).context("engine startup")?;
            *worker = Some(thread);
            let mut backend = Self::native(server::api::router(app.clone()));
            if app.private_scores() {
                backend.observer = Some(probe4::Observer::new(PrivateChannel(app)));
            }
            return Ok(backend);
        }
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

#[cfg(feature = "probe4")]
pub(super) use private::{PrivateChannel, PrivateTicket};

#[cfg(feature = "probe4")]
mod private {
    use super::*;
    use server::api::{
        App, prepare,
        probe4::{Binding, Ticket},
    };
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    #[derive(Clone)]
    pub(crate) struct PrivateChannel(pub(super) Arc<App>);

    pub(crate) struct PrivateTicket {
        ticket: Ticket,
        binding: Binding,
    }

    impl PrivateChannel {
        pub(crate) fn bind(&self, req: &Value, until: Instant) -> Option<PrivateTicket> {
            let meta = &req["metadata"];
            let binding = Binding::from_snapshot(req);
            let ticket = self.0.probe_ticket(
                meta["session_id"].as_str()?,
                meta["branch_id"].as_str()?,
                binding,
                until,
            )?;
            Some(PrivateTicket { ticket, binding })
        }

        pub(crate) fn render(&self, req: &Value) -> Option<String> {
            let prepared = prepare(&self.0, req).ok()?;
            if !prepared.images.is_empty()
                || prepared.thinking
                || prepared.call_seed.is_some()
                || self.0.tok.encode(&prepared.prompt, true) != prepared.ids
            {
                return None;
            }
            Some(prepared.prompt)
        }

        pub(crate) fn score(
            &self,
            token: PrivateTicket,
            views: [&str; 4],
            stop: Arc<AtomicBool>,
        ) -> Option<()> {
            let value = tokio::runtime::Handle::current()
                .block_on(
                    self.0
                        .probe_four(token.ticket, token.binding, views, stop.clone()),
                )
                .ok()?;
            (value.binding == token.binding
                && !stop.load(Ordering::Acquire)
                && value.scores.iter().flatten().all(|v| v.is_finite()))
            .then_some(())
        }
    }
}
