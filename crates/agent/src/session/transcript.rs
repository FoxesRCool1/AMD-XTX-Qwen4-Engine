//! Only appends preserve the identity of an ordered transcript. A clone,
//! clear, deserialization, compaction or mutable borrow starts a new
//! lineage. The shared slice cannot mutate earlier messages.
use super::*;
use std::sync::Arc;

#[derive(Default, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Transcript {
    entries: Vec<Value>,
    #[serde(skip)]
    lineage: Arc<()>,
}

impl Transcript {
    pub fn push(&mut self, message: Value) {
        self.entries.push(message);
    }

    pub fn extend(&mut self, messages: impl IntoIterator<Item = Value>) {
        self.entries.extend(messages);
    }

    pub fn get_mut(&mut self, index: usize) -> Option<&mut Value> {
        self.lineage = Arc::default();
        self.entries.get_mut(index)
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn lineage(&self) -> Arc<()> {
        self.lineage.clone()
    }
}

impl Clone for Transcript {
    fn clone(&self) -> Self {
        self.entries.clone().into()
    }
}

impl From<Vec<Value>> for Transcript {
    fn from(entries: Vec<Value>) -> Self {
        Self {
            entries,
            lineage: Arc::default(),
        }
    }
}

impl std::ops::Deref for Transcript {
    type Target = [Value];
    fn deref(&self) -> &[Value] {
        &self.entries
    }
}
