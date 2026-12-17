//! OpenAI-compatible inference server. See `--help` for options.
//!
//! `--spec 3` takes three margins. `--suffix K` verifies the continuation of a previous
//! match of K ≥ 3 tokens. The default `auto` requires eight tokens in answers and six in
//! tool calls, and skips thinking. `--no-suffix` uses only MTP. In tool calls, auto drafts
//! three tokens with margins 0.5, 1, 2. Use `--call-margins` to change them or
//! `--no-call-margins` to retain the request's depth.
//!
//! `--prefill` defaults to `f16` with either cache format.
//! `split` uses split operands throughout. `PF_F16` supplies a fallback for an omitted option.
//! `--round-log FILE` records draft sources, counts, margins and timings as JSONL.
//!
//! `--mmproj FILE` enables base64 images. Both resize targets default to 1024 tokens.
//! `--image-strict-max` enforces the upper limit. The vision tower streams any weights
//! that do not fit above `--vision-reserve MIB` (minimum 256 MiB) from host memory.
//!
//! Startup reads the tokenizer and template from the model. The first chat request
//! loads the weights after a VRAM budget check unless `--preload` was requested.

#[macro_use(eprintln)]
extern crate stdio;

use server::startup::{die, start_interruptible};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
fn main() {
    let shutdown = Arc::new(AtomicBool::new(false));
    let Some((addr, router, worker)) =
        start_interruptible(std::env::args().skip(1).collect(), None, shutdown.clone())
    else {
        return;
    };
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let listener = tokio::net::TcpListener::bind(&addr)
            .await
            .unwrap_or_else(|e| die(format!("cannot listen on {addr}: {e}")));
        if !listener.local_addr().is_ok_and(|a| a.ip().is_loopback()) {
            eprintln!("crimson-server: warning: non-loopback listener without authentication. Restrict access to trusted clients.");
        }
        eprintln!("crimson-server: listening on http://{addr}");
        let serve = axum::serve(listener, router);
        #[cfg(unix)]
        let mut term =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap();
        #[cfg(unix)]
        let terminate = term.recv();
        #[cfg(windows)]
        let mut term = tokio::signal::windows::ctrl_break().unwrap();
        #[cfg(windows)]
        let terminate = term.recv();
        #[cfg(not(any(unix, windows)))]
        let terminate = std::future::pending::<()>();
        tokio::select! {
            r = serve => r.unwrap(),
            _ = tokio::signal::ctrl_c() => {}
            _ = terminate => {}
        }
    });
    // Dropping the runtime drops every connection: running requests are cancelled, the job channel
    // closes, and the engine thread frees the card before the process ends.
    shutdown.store(true, Ordering::Release);
    drop(rt);
    worker.join().unwrap();
}
