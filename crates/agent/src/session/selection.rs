//! The latest model_switch event, across branches, is the session binding.
//! Its SQLite sequence is the epoch. Branch restore cannot rewind consent.
use super::*;

impl Store {
    pub(crate) fn selection(&self) -> Result<Option<(i64, backend::Selection)>> {
        let row: Option<(i64, String)> = self
            .db
            .query_row(
                "select seq,data from events where kind='model_switch' order by seq desc limit 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        row.map(|(seq, raw)| {
            portable::verify(&self.db, seq)?;
            let data: Value = serde_json::from_str(&raw)?;
            Ok((seq, serde_json::from_value(data["target"].clone())?))
        })
        .transpose()
    }

    pub(crate) fn recovery_point(&self, receipt: Option<&str>) -> Result<State> {
        ensure!(
            self._lock.is_some()
                && self.workflow.is_none()
                && self.branch_head(&self.branch)? == self.head,
            "session writer required at the current head"
        );
        let mut state = self.load(self.head, false)?;
        if let Some(call) = receipt {
            ensure!(state.pending.as_deref() == Some(call) && self.db.query_row(
                "select kind='tool_start' and json_extract(data,'$.call_id')=? from events where seq=?",
                params![call,self.head], |r| r.get::<_,bool>(0))?, "unmatched execution receipt");
            validate_messages(&state.messages)?;
        } else {
            state.validate_commit()?;
        }
        self.verify_objects(&mut state)?;
        state.validate_pins(self.head)?;
        portable::verify_plans(&self.db)?;
        Ok(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Router,
        http::{StatusCode, Uri},
    };
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    fn model() -> Value {
        json!({"data":[{"id":"local","meta":{"chat_protocol":"amd-engine-chat-v1",
            "engine":{"seqs":1,"seq_ctx":32768}}}]})
    }

    fn local(busy: bool, crash: bool) -> Backend {
        let asleep = Arc::new(AtomicBool::new(false));
        Backend::native(Router::new().fallback(move |uri:Uri| {
            let asleep = asleep.clone();
            async move {
                let body = match uri.path() {
                    "/v1/models" => model(),
                    "/health" => {
                        let sleeping = asleep.load(Ordering::Acquire);
                        json!({"status":"ok","pending":u8::from(busy),"loaded":!sleeping,"asleep":sleeping})
                    }
                    "/sleep" => {
                        assert!(!busy);
                        asleep.store(true,Ordering::Release);
                        json!({"ok":true})
                    }
                    "/resume" if crash => std::process::exit(83),
                    "/resume" => {
                        asleep.store(false,Ordering::Release);
                        json!({"ok":true})
                    }
                    "/v1/chat/completions" => return (StatusCode::SERVICE_UNAVAILABLE,"cannot reload".to_string()),
                    _ => panic!("unexpected local request"),
                };
                (StatusCode::OK, body.to_string())
            }
        }))
    }

    fn open(root: &Path) -> Result<(Store, State)> {
        let project = root.join("project");
        fs::create_dir_all(&project)?;
        Store::open_at(
            &root.join("session"),
            &project,
            "test",
            true,
            Projection::Current,
            None,
            &mut |_| {},
        )
    }

    async fn fail(root: &Path, busy: bool, crash: bool) -> Result<()> {
        let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let port = socket.local_addr()?.port();
        let router = Router::new().fallback(|uri: Uri| async move {
            match uri.path() {
                "/v1/models" => (StatusCode::OK, model().to_string()),
                "/health" => (
                    StatusCode::OK,
                    json!({"status":"ok","pending":0,"loaded":false}).to_string(),
                ),
                "/v1/chat/completions" => {
                    (StatusCode::SERVICE_UNAVAILABLE, "cannot load".to_string())
                }
                _ => panic!("session leaked after failed probe"),
            }
        });
        let handle = tokio::spawn(async move { axum::serve(socket, router).await.unwrap() });
        let (mut db, mut s) = open(root)?;
        let mut backend = local(busy, crash);
        let pin = s.edit_pin("/pin", "keep this", db.head + 1)?.unwrap();
        db.save(&s, "/pin", pin, true)?;
        let prior = db.head;
        let mut job = Job {
            db: &mut db,
            s: &mut s,
            backend: &mut backend,
            opt: &invocation::defaults(),
        };
        let req = handoff::Request::parse(&format!("{port} --apply"))?;
        let err = job.change_model(req, None).await.unwrap_err();
        handle.abort();
        assert_eq!(db.head, prior);
        assert!(db.selection()?.is_none());
        assert_eq!(db.load(prior, true)?.pins, ["keep this"]);
        if busy {
            assert!(err.to_string().contains("busy"), "{err:#}");
            backend.config().await?;
        } else {
            assert!(err.to_string().contains("paused"), "{err:#}");
            assert!(backend.config().await.is_err());
        }
        Ok(())
    }

    #[tokio::test]
    async fn m40_double_failure_pauses_and_busy_worker_never_sleeps() -> Result<()> {
        for busy in [true, false] {
            let root = std::env::temp_dir().join(format!(
                "ma10-{}-{}-{busy}",
                std::process::id(),
                stamp()
            ));
            fs::create_dir(&root)?;
            fail(&root, busy, false).await?;
            fs::remove_dir_all(root)?;
        }
        Ok(())
    }

    #[tokio::test]
    async fn m41_crash_on_private_reload_recovers_prior_head() -> Result<()> {
        // A child exits at the first wake after confirmed sleep and failed load.
        if let Some(path) = std::env::var_os("MA10_TEST_CHILD") {
            return fail(Path::new(&path), false, true).await;
        }
        let root =
            std::env::temp_dir().join(format!("ma10-child-{}-{}", std::process::id(), stamp()));
        fs::create_dir(&root)?;
        let status = std::process::Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "session::selection::tests::m41_crash_on_private_reload_recovers_prior_head",
            ])
            .env("MA10_TEST_CHILD", &root)
            .status()?;
        assert_eq!(status.code(), Some(83));
        let (db, s) = open(&root)?;
        assert_eq!(s.pins, ["keep this"]);
        assert!(db.selection()?.is_none());
        db.recovery_point(None)?;
        drop(db);
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
