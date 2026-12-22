//! Binary in-memory storage for a single worker.

use std::hash::RandomState;

use bytes::Bytes;
use hashbrown::{HashMap, hash_map::EntryRef};

/// An independent collection of binary entries with no capacity limit enforced.
#[derive(Default)]
pub struct Shard {
    // Use randomized hashing for untrusted keys.
    entries: HashMap<Box<[u8]>, Bytes, RandomState>,
}

impl Shard {
    /// Creates an empty shard.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts or replaces a value. Empty keys and values are valid.
    ///
    /// Copy only the supplied slices so a small entry cannot pin a receive
    /// buffer. On replacement, keep the existing key and entry count.
    pub fn set(&mut self, key: &[u8], value: &[u8]) {
        self.set_owned(key, Bytes::copy_from_slice(value));
    }

    pub(crate) fn set_owned(&mut self, key: &[u8], value: Bytes) {
        match self.entries.entry_ref(key) {
            EntryRef::Occupied(mut entry) => {
                entry.insert(value);
            }
            EntryRef::Vacant(entry) => {
                entry.insert_with_key(Box::from(key), value);
            }
        }
    }

    /// Borrows the stored value without copying, or returns None if absent.
    pub fn get(&self, key: &[u8]) -> Option<&Bytes> {
        self.entries.get(key)
    }

    /// Removes the entry and returns true only if the key was present.
    pub fn delete(&mut self, key: &[u8]) -> bool {
        self.entries.remove(key).is_some()
    }

    /// Returns true for any stored key, including one with an empty value.
    pub fn exists(&self, key: &[u8]) -> bool {
        self.entries.contains_key(key)
    }

    /// Returns the number of distinct keys.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns true when no keys are stored.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::Shard;

    #[test]
    fn reads_inserted_value_and_reports_missing_keys() {
        let mut shard = Shard::new();
        assert!(shard.is_empty());
        shard.set(b"key", b"value");
        assert_eq!(shard.get(b"key").unwrap().as_ref(), b"value");
        assert!(shard.exists(b"key"));
        assert_eq!(shard.get(b"missing"), None);
        assert!(!shard.exists(b"missing"));
    }

    #[test]
    fn overwrite_keeps_key_allocation_and_count() {
        let mut shard = Shard::new();
        shard.set(b"k", b"first");
        let original = shard.entries.keys().next().unwrap().as_ptr();
        shard.set(b"k", b"second");
        assert_eq!(shard.entries.keys().next().unwrap().as_ptr(), original);
        assert_eq!(shard.len(), 1);
        assert_eq!(shard.get(b"k").unwrap().as_ref(), b"second");
    }

    #[test]
    fn delete_changes_count_only_for_present_keys() {
        let mut shard = Shard::new();
        shard.set(b"a", b"1");
        shard.set(b"b", b"2");
        assert_eq!(shard.len(), 2);
        assert!(shard.delete(b"a"));
        assert!(!shard.delete(b"a"));
        assert_eq!(shard.get(b"a"), None);
        assert_eq!(shard.len(), 1);
        assert!(shard.delete(b"b"));
        assert!(shard.is_empty());
    }

    #[test]
    fn binary_entries_are_independent_of_the_input_buffer() {
        let mut shard = Shard::new();
        let mut buffer = vec![0; 65536];
        buffer[..4].copy_from_slice(&[255, 0, 0, 254]);
        shard.set(&buffer[..2], &buffer[2..4]);
        buffer.fill(1);
        assert_eq!(shard.get(&[255, 0]).unwrap().as_ref(), &[0, 254]);
        assert!(!shard.exists(&[255]));
    }

    #[test]
    fn empty_key_and_value_are_present() {
        let mut shard = Shard::new();
        shard.set(b"", b"");
        assert!(shard.exists(b""));
        assert!(shard.get(b"").unwrap().is_empty());
        assert!(!shard.is_empty());
    }

    #[test]
    fn preserves_large_web_content() {
        let mut shard = Shard::new();
        let page = b"<p>BeeCache</p>\n".repeat(65536);
        shard.set(b"/index.html", &page);
        assert_eq!(shard.get(b"/index.html").unwrap().as_ref(), page);
    }

    #[test]
    fn shards_own_independent_entries() {
        let mut first = Shard::new();
        let mut second = Shard::new();
        first.set(b"k", b"a");
        assert!(!second.exists(b"k"));
        second.set(b"k", b"b");
        assert!(first.delete(b"k"));
        assert_eq!(second.get(b"k").unwrap().as_ref(), b"b");
    }
}
