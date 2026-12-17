use crate::{Bundle, Decision, Input, Result};
use std::sync::mpsc::{self, SyncSender};
use std::time::{Duration, Instant};

type Work = (Input, Instant, SyncSender<Result<Decision>>);

/// One encoder per server. Never called by the GPU thread.
pub struct Worker {
    sender: Option<SyncSender<Work>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        drop(self.sender.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Worker {
    pub fn new(bundle: Bundle) -> Result<Self> {
        Self::spawn(move |x| bundle.score(&bundle.features(x)?))
    }

    fn spawn(predict: impl Fn(&Input) -> Result<Decision> + Send + 'static) -> Result<Self> {
        let (tx, rx) = mpsc::sync_channel::<Work>(2);
        let thread = std::thread::Builder::new()
            .name("decision".into())
            .spawn(move || {
                while let Ok((x, deadline, out)) = rx.recv() {
                    if Instant::now() < deadline {
                        let _ = out.try_send(predict(&x));
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            sender: Some(tx),
            thread: Some(thread),
        })
    }

    pub fn ask(&self, input: Input, wait: Duration) -> Result<Decision> {
        let deadline = Instant::now() + wait;
        let (tx, rx) = mpsc::sync_channel(1);
        self.sender
            .as_ref()
            .unwrap()
            .try_send((input, deadline, tx))
            .map_err(|_| "queue full or worker stopped")?;
        let result = rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| "deadline")?;
        if Instant::now() > deadline {
            return Err("deadline".into());
        }
        result
    }
}

#[test]
fn bounded_and_expired() {
    let (ready, rx) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    let w = Worker::spawn(move |_| {
        ready.send(()).unwrap();
        let _ = gate.recv();
        Err("blocked".into())
    })
    .unwrap();
    std::thread::scope(|s| {
        s.spawn(|| assert!(w.ask(Input::default(), Duration::from_secs(2)).is_err()));
        rx.recv_timeout(Duration::from_secs(1)).unwrap();
        for _ in 0..2 {
            assert_eq!(
                w.ask(Input::default(), Duration::from_millis(1))
                    .unwrap_err(),
                "deadline"
            );
        }
        assert!(
            w.ask(Input::default(), Duration::from_secs(1))
                .unwrap_err()
                .starts_with("queue full")
        );
        release.send(()).unwrap();
    });
}

#[test]
fn shutdown_joins_encoder() {
    struct Encoder(std::sync::Arc<std::sync::atomic::AtomicBool>);
    impl Drop for Encoder {
        fn drop(&mut self) {
            std::thread::sleep(Duration::from_millis(20));
            self.0.store(true, std::sync::atomic::Ordering::Release);
        }
    }
    let stopped = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let encoder = Encoder(stopped.clone());
    let worker = Worker::spawn(move |_| {
        std::hint::black_box(&encoder);
        Err("unused".into())
    })
    .unwrap();
    drop(worker);
    assert!(stopped.load(std::sync::atomic::Ordering::Acquire));
}
