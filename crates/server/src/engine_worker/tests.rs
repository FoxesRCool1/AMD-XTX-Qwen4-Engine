use super::*;
use std::sync::mpsc;

#[test]
fn only_a_fatal_load_stops_the_worker() {
    for fatal in [false, true] {
        let (tx, rx) = mpsc::channel();
        let stopped = Arc::new(AtomicBool::new(false));
        let flag = stopped.clone();
        let worker = std::thread::spawn(move || {
            run_loop(&rx, true, flag, |_| {
                Err(failure(if fatal {
                    gpu::Error::DeviceLost("injected".into())
                } else {
                    gpu::Error::OutOfBudget {
                        heap: gpu::Heap::Device,
                        need: 2,
                        free: 1,
                    }
                }))
            });
        });
        // An unload synchronizes with the preload attempt while the worker is still alive.
        let (done, released) = tokio::sync::oneshot::channel();
        let permits = Arc::new(tokio::sync::Semaphore::new(1));
        tx.send(Command::Unload {
            done,
            _slot: Arc::new(permits.try_acquire_owned().unwrap()),
        })
        .unwrap();
        assert_eq!(released.blocking_recv().is_err(), fatal);
        assert_eq!(stopped.load(Ordering::Acquire), fatal);
        drop(tx);
        worker.join().unwrap();
        assert!(stopped.load(Ordering::Acquire));
    }
}

/// Whoever sees the confirmation may send the next control request at once. The server admits one at
/// a time, so a permit that is still held then refuses `/resume` right after `/sleep`.
#[test]
fn a_confirmed_unload_has_returned_its_permit() {
    let permits = Arc::new(tokio::sync::Semaphore::new(1));
    for round in 0..1000 {
        // Alternate between an unload that ends a loaded session and one between two sessions.
        let loaded = round % 2 == 0;
        let (tx, rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            run_loop(&rx, loaded, Default::default(), |next| {
                *next = rx.recv().ok();
                Ok(())
            });
        });
        let (done, released) = tokio::sync::oneshot::channel();
        let _slot = Arc::new(permits.clone().try_acquire_owned().unwrap());
        tx.send(Command::Unload { done, _slot }).unwrap();
        released.blocking_recv().unwrap();
        assert_eq!(permits.available_permits(), 1, "loaded: {loaded}");
        drop(tx);
        worker.join().unwrap();
    }
}

#[test]
fn budget_refusal_unloads_and_next_job_retries() {
    use crate::worker::{GenRequest, Job, Sampling, Sink};
    struct Reply(mpsc::Sender<Result<GenStats, Failure>>);
    impl Sink for Reply {
        fn tokens(&mut self, _: &[u32]) -> bool {
            true
        }
        fn finish(self: Box<Self>, result: Result<GenStats, Failure>) {
            self.0.send(result).unwrap();
        }
    }
    let (tx, rx) = mpsc::channel();
    let (result, responses) = mpsc::channel();
    for _ in 0..2 {
        tx.send(Command::Gen(Box::new(Job {
            req: GenRequest {
                scope: None,
                checkpoint: false,
                checkpoint_read_only: false,
                checkpoint_interval: 0,
                swarm_pair: None,
                swarm: None,
                cache_prompt: false,
                match_prefill: false,
                prompt: vec![1],
                images: vec![],
                max_tokens: 1,
                sampling: Sampling::THINKING,
                seed: Some(1),
                think_budget: None,
                thinking: false,
            },
            sink: Box::new(Reply(result.clone())),
            cancel: Default::default(),
            queued: Instant::now(),
        })))
        .unwrap();
    }
    drop(tx);
    let loaded = AtomicBool::new(false);
    let mut attempts = 0;
    run_loop(&rx, false, Default::default(), |next| {
        assert!(!loaded.swap(true, Ordering::Relaxed));
        let _guard = Unload(&loaded);
        attempts += 1;
        if attempts == 1 {
            return Err(failure(gpu::Error::OutOfBudget {
                heap: gpu::Heap::Host,
                need: 1,
                free: 0,
            }));
        }
        let Some(Command::Gen(job)) = next.take() else {
            unreachable!()
        };
        job.sink.finish(Ok(GenStats::default()));
        Ok(())
    });
    assert!(matches!(
        responses.try_recv(),
        Ok(Err(Failure::Unavailable(_)))
    ));
    assert!(responses.try_recv().unwrap().is_ok());
    assert_eq!(attempts, 2);
    assert!(!loaded.load(Ordering::Relaxed));
}

#[test]
fn retryable_load_errors_wait_for_retirement_and_preserve_the_error() {
    use std::cell::Cell;
    for err in [
        gpu::Error::Cancelled,
        gpu::Error::OutOfBudget {
            heap: gpu::Heap::Bar,
            need: 123,
            free: 0,
        },
    ] {
        let samples = Cell::new(0);
        let original = err.to_string();
        let result = finish(Err(failure(err)), [0; 3], Some(123), || {
            samples.set(samples.get() + 1);
            Some(if samples.get() == 1 { 1 << 30 } else { 123 })
        });
        assert!(matches!(result, Err(Failure::Unavailable(e)) if e.contains(&original)));
        assert_eq!(samples.get(), 2);
    }
    let fatal = Err(Failure::Internal("lost".into()));
    assert!(matches!(finish(fatal, [1; 3], Some(0), || unreachable!()),
                     Err(Failure::Internal(e)) if e == "lost"));
}
