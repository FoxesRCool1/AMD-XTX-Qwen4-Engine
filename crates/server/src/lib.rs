//! OpenAI-compatible server for the engine (TODO Phase 8).
//!
//! * [`api`]: the HTTP routes; a chat request becomes a rendered, tokenized prompt and a [`worker::Job`].
//! * [`worker`]: the job a request hands to the GPU thread, and what comes back.
//! * [`engine_worker`] manages lazy loading, one or two resident sequences and idle unloading.
//! * [`tower`]: the vision tower beside the model — image embeddings for the engine thread.
//! * [`text`]: token bytes → reasoning / content deltas, stop strings.

#[cfg(not(test))]
#[macro_use(eprintln)]
extern crate stdio;

pub mod api;
mod args;
pub mod budget;
pub mod engine_worker;
mod profile;
pub mod rounds;
pub mod startup;
pub mod text;
pub mod tower;
pub mod worker;
