//! Tool registry, search and selection. Host only, no model, no I/O beyond explicit files.
//! The registry describes capabilities. It never grants a right: the agent's executor
//! checks the current policy again right before every call.
pub mod bm25;
pub mod catalog;
pub mod entry;
pub mod features;
pub mod handle;
pub mod head;
pub mod rank;
pub mod registry;
pub mod schema;
pub mod select;
pub mod text;
pub mod vector;

pub use entry::{Effect, Entry};
pub use rank::{Mode, Ranked, Ranker};
pub use registry::{Access, Registry, Snapshot};
pub use select::{Limits, Selection};

use sha2::{Digest, Sha256};

pub fn sha(data: impl AsRef<[u8]>) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
