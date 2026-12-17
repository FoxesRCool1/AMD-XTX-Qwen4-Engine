//! Preserve the original ordered JSON representation. Any mutable borrow
//! invalidates the digest, including edits, imports and map entry APIs.
use super::*;
use std::ops::{Deref, DerefMut};
use std::sync::OnceLock;

type Map = BTreeMap<String, String>;

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Tree {
    files: Map,
    #[serde(skip)]
    digest: OnceLock<String>,
}

impl Tree {
    pub fn new() -> Self {
        Self::default()
    }
}

pub fn fingerprint(t: &Tree) -> String {
    t.digest
        .get_or_init(|| hash(serde_json::to_vec(&t.files).unwrap()))
        .clone()
}

impl PartialEq for Tree {
    fn eq(&self, other: &Self) -> bool {
        self.files == other.files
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
        self.digest.take();
        &mut self.files
    }
}
impl<const N: usize> From<[(String, String); N]> for Tree {
    fn from(items: [(String, String); N]) -> Self {
        Self {
            files: Map::from(items),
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
        self.files.into_iter()
    }
}

#[test]
fn edits_invalidate_the_digest_without_affecting_the_origin() {
    let origin = Tree::from([("a".into(), "1".into())]);
    let first = fingerprint(&origin);
    let mut next = origin.clone();
    *next.get_mut("a").unwrap() = "2".into();
    assert_eq!(first, hash(r#"{"a":"1"}"#));
    assert_ne!(first, fingerprint(&next));
    assert_eq!(first, fingerprint(&origin));
    assert_eq!(fingerprint(&next), hash(serde_json::to_vec(&next).unwrap()));
}
