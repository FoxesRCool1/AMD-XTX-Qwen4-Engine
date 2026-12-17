//! Ctrl+C, `kill` and a closed terminal window stop the running work in the same way: children end and the
//! session stays usable. After SIGTERM and SIGHUP the process then ends with the signal it got.
use std::sync::atomic::{AtomicI32, Ordering};
use tokio::signal::unix::{Signal, SignalKind, signal};

static LAST: AtomicI32 = AtomicI32::new(0);

fn action(number: i32) -> libc::sigaction {
    // SAFETY: a zeroed sigaction is valid, and the call only fills it.
    unsafe {
        let mut old = std::mem::zeroed();
        libc::sigaction(number, std::ptr::null(), &mut old);
        old
    }
}

/// None if the signal is ignored on purpose, as under `nohup`.
fn listen(number: i32) -> Option<Signal> {
    (action(number).sa_sigaction != libc::SIG_IGN)
        .then(|| signal(SignalKind::from_raw(number)).ok())
        .flatten()
}

pub(crate) fn ended() -> bool {
    LAST.load(Ordering::Relaxed) != 0
}

/// SIGTERM or SIGHUP: the whole process has to end, not only the turn.
pub(crate) async fn end() {
    async fn one(number: i32) {
        match listen(number) {
            Some(mut signal) => {
                signal.recv().await;
                LAST.store(number, Ordering::Relaxed);
            }
            None => std::future::pending().await,
        }
    }
    if !ended() {
        tokio::select! { _ = one(libc::SIGTERM) => {}, _ = one(libc::SIGHUP) => {} }
    }
}

/// Anything that stops the current turn.
pub(crate) async fn stop() {
    tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = end() => {} }
}

/// A caller such as a shell or service manager sees that its own signal ended the program.
pub(crate) fn pass_on() {
    let number = LAST.load(Ordering::Relaxed);
    if number != 0 {
        eprintln!("crimson: stopped by a signal, the session is saved");
        // SAFETY: both calls take plain numbers.
        unsafe {
            libc::signal(number, libc::SIG_DFL);
            libc::raise(number);
        }
    }
}

/// The terminal client ends with 0 after SIGTERM.
pub(crate) fn settle_terminate() {
    let _ = LAST.compare_exchange(libc::SIGTERM, 0, Ordering::Relaxed, Ordering::Relaxed);
}

/// While the line client waits for input nothing runs, and a signal may end it at once. Tokio never gives a
/// signal back: without this Ctrl+C had no effect after the first turn.
pub(crate) struct Waiting(Vec<(i32, libc::sigaction)>);

impl Waiting {
    pub fn new() -> Self {
        Self(
            [libc::SIGINT, libc::SIGTERM, libc::SIGHUP]
                .map(|number| (number, action(number)))
                .into_iter()
                .filter(|(_, old)| old.sa_sigaction != libc::SIG_IGN)
                // SAFETY: plain numbers, and `drop` puts the action back.
                .inspect(|(number, _)| unsafe {
                    libc::signal(*number, libc::SIG_DFL);
                })
                .collect(),
        )
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        for (number, old) in &self.0 {
            // SAFETY: the action comes from the same call in `new`.
            unsafe {
                libc::sigaction(*number, old, std::ptr::null_mut());
            }
        }
    }
}
