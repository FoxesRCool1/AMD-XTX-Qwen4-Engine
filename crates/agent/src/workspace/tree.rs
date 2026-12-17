//! Preserve the original ordered JSON representation. Any mutable borrow
//! invalidates the digest, including edits, imports and map entry APIs.
use super::*;
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, OnceLock};

type Map = BTreeMap<String, String>;

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Tree {
    files: Arc<Map>,
    #[serde(skip)]
    encoded: Arc<OnceLock<(String, Vec<u8>)>>,
}

impl Tree {
    pub fn new() -> Self {
        Self::default()
    }
    fn encoded(&self) -> &(String, Vec<u8>) {
        self.encoded.get_or_init(|| {
            let bytes = serde_json::to_vec(&self.files).unwrap();
            (hash(&bytes), bytes)
        })
    }

    pub(crate) fn matches_bytes(&self, bytes: &[u8]) -> bool {
        self.encoded().1 == bytes
    }

    pub(crate) fn persist(&self, obj: &Objects) -> Result<()> {
        let (key, bytes) = self.encoded();
        obj.ensure_object(key, bytes)
    }
}

pub fn fingerprint(t: &Tree) -> String {
    t.encoded().0.clone()
}

impl PartialEq for Tree {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.files, &other.files) || self.files == other.files
    }
}

impl Deref for Tree {
    type Target = Map;
    fn deref(&self) -> &Map {
        &self.files
    }
}
impl DerefMut for Tree {
    fn deref_mut(&mut self) -> &mut Map {
        if let Some(cache) = Arc::get_mut(&mut self.encoded) {
            cache.take();
        } else {
            self.encoded = Default::default();
        }
        Arc::make_mut(&mut self.files)
    }
}
impl<const N: usize> From<[(String, String); N]> for Tree {
    fn from(items: [(String, String); N]) -> Self {
        Self {
            files: Map::from(items).into(),
            ..Self::default()
        }
    }
}
impl<'a> IntoIterator for &'a Tree {
    type Item = (&'a String, &'a String);
    type IntoIter = std::collections::btree_map::Iter<'a, String, String>;
    fn into_iter(self) -> Self::IntoIter {
        self.files.iter()
    }
}
impl IntoIterator for Tree {
    type Item = (String, String);
    type IntoIter = std::collections::btree_map::IntoIter<String, String>;
    fn into_iter(self) -> Self::IntoIter {
        Arc::unwrap_or_clone(self.files).into_iter()
    }
}

#[test]
fn edits_invalidate_the_digest_without_affecting_the_origin() {
    let origin = Tree::from([("a".into(), "1".into())]);
    let first = fingerprint(&origin);
    let mut next = origin.clone();
    assert!(Arc::ptr_eq(&origin.files, &next.files));
    *next.get_mut("a").unwrap() = "2".into();
    assert_eq!(first, hash(r#"{"a":"1"}"#));
    assert_ne!(first, fingerprint(&next));
    assert_eq!(first, fingerprint(&origin));
    assert_eq!(fingerprint(&next), hash(serde_json::to_vec(&next).unwrap()));
}
