use super::{Entry, Shard};
use std::sync::Arc;

// Model strong and weak counts separately from the inline key handle.
pub(super) const KEY_HEADER: usize = 2 * size_of::<usize>();

/// Physical storage at one instant. Byte fields overlap as detailed in
/// docs/architecture/MEMORY.md. Allocator and private node costs are unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryUsage {
    pub entries: usize,
    pub key_bytes: usize,
    pub value_bytes: usize,
    pub payload_bytes: usize,
    pub map_capacity: usize,
    pub map_bytes: usize,
    /// Included in map_bytes.
    pub entry_metadata_bytes: usize,
    pub key_header_bytes: usize,
    pub eviction_index_bytes: usize,
    pub events: usize,
    pub event_key_bytes: usize,
    pub event_metadata_bytes: usize,
    pub wheel_slot_bytes: usize,
    pub accounted_bytes: usize,
    /// All modeled non-payload storage.
    pub estimated_overhead_bytes: usize,
}

pub(super) fn add(a: usize, b: usize) -> usize {
    a.checked_add(b).expect("storage accounting overflow")
}

pub(super) fn sub(a: usize, b: usize) -> usize {
    a.checked_sub(b).expect("storage accounting underflow")
}

pub(super) fn layout<T>(count: usize) -> usize {
    count
        .checked_mul(size_of::<T>())
        .expect("storage layout overflow")
}

#[derive(Default)]
pub(super) struct Payload {
    pub keys: usize,
    pub values: usize,
}

impl Payload {
    pub fn remove(&mut self, key: &[u8], entry: &Entry) {
        self.keys = sub(self.keys, key.len());
        self.values = sub(self.values, entry.value.len());
    }
}

impl Shard {
    /// O(1), including logically expired entries until physically removed.
    pub fn memory_usage(&self) -> MemoryUsage {
        let entries = self.entries.len();
        let key_bytes = self.payload.keys;
        let value_bytes = self.payload.values;
        let payload_bytes = add(key_bytes, value_bytes);
        let map_bytes = self.entries.allocation_size();
        let (events, event_key_bytes, event_metadata_bytes, wheel_slot_bytes) = self.wheel.usage();
        let key_header_bytes = layout::<[usize; 2]>(entries);
        let eviction_index_bytes = match &self.index {
            super::Index::None => 0,
            super::Index::Sieve(index) => index.bytes(),
            super::Index::Lru(index) => index.borrow().bytes(),
        };
        let estimated_overhead_bytes = [
            key_header_bytes,
            eviction_index_bytes,
            map_bytes,
            wheel_slot_bytes,
            event_key_bytes,
            event_metadata_bytes,
        ]
        .into_iter()
        .fold(size_of::<Shard>(), add);
        MemoryUsage {
            entries,
            key_bytes,
            value_bytes,
            payload_bytes,
            map_capacity: self.entries.capacity(),
            map_bytes,
            entry_metadata_bytes: layout::<(Arc<[u8]>, Entry)>(entries),
            key_header_bytes,
            eviction_index_bytes,
            events,
            event_key_bytes,
            event_metadata_bytes,
            wheel_slot_bytes,
            estimated_overhead_bytes,
            accounted_bytes: add(payload_bytes, estimated_overhead_bytes),
        }
    }
}

#[cfg(test)]
pub(super) fn verify(s: &Shard) {
    let key_bytes: usize = s.entries.keys().map(|k| k.len()).sum();
    let value_bytes: usize = s.entries.values().map(|v| v.value.len()).sum();
    let entries = s.entries.values().fold(0, |n, _| n + 1);
    let (events, event_key_bytes, event_metadata_bytes, wheel_slot_bytes) = s.wheel.scan();
    let map_bytes = s.entries.allocation_size();
    let payload_bytes = key_bytes + value_bytes;
    let key_header_bytes = entries * KEY_HEADER;
    let eviction_index_bytes = match &s.index {
        super::Index::None => 0,
        super::Index::Sieve(_) => entries * super::sieve::INDEX_BYTES,
        super::Index::Lru(index) => index.borrow().nodes.capacity() * size_of::<super::lru::Node>(),
    };
    let accounted_bytes = std::mem::size_of_val(s)
        + key_header_bytes
        + eviction_index_bytes
        + payload_bytes
        + map_bytes
        + event_key_bytes
        + event_metadata_bytes
        + wheel_slot_bytes;
    assert_eq!(
        s.memory_usage(),
        MemoryUsage {
            entries,
            key_bytes,
            value_bytes,
            payload_bytes,
            map_capacity: s.entries.capacity(),
            map_bytes,
            entry_metadata_bytes: entries * size_of::<(Arc<[u8]>, Entry)>(),
            key_header_bytes,
            eviction_index_bytes,
            events,
            event_key_bytes,
            event_metadata_bytes,
            wheel_slot_bytes,
            accounted_bytes,
            estimated_overhead_bytes: accounted_bytes - payload_bytes
        }
    );
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[should_panic(expected = "accounting overflow")]
    fn overflow() {
        add(usize::MAX, 1);
    }
    #[test]
    #[should_panic(expected = "accounting underflow")]
    fn underflow() {
        sub(0, 1);
    }
    #[test]
    #[should_panic(expected = "layout overflow")]
    fn oversized_layout() {
        layout::<Entry>(usize::MAX);
    }
    #[test]
    fn compact_slice() {
        let mut s = Shard::new();
        let b = bytes::Bytes::from(vec![42; 1 << 20]).slice(50..52);
        s.set_with_options(b"k", b.clone(), super::super::SetCondition::Always, None)
            .unwrap();
        assert_ne!(b.as_ptr(), s.get(b"k").unwrap().as_ptr());
        assert_eq!(s.memory_usage().value_bytes, 2);
    }
    #[test]
    fn growth_and_repeated_replacements() {
        let mut s = Shard::new();
        let other = Shard::new();
        let empty = other.memory_usage();
        verify(&s);
        assert_eq!(empty.map_bytes, 0);
        assert!(empty.wheel_slot_bytes > 0);
        s.set(b"", b"").unwrap();
        verify(&s);
        let small = s.memory_usage();
        for i in 0..200u16 {
            let key = i.to_le_bytes();
            for value in [&[0, 255][..], &[1; 1024], &[]] {
                s.set(&key, value).unwrap();
                verify(&s);
            }
        }
        assert!(s.memory_usage().map_bytes > small.map_bytes);
        assert!(s.memory_usage().map_capacity > small.map_capacity);
        s.set(b"", &vec![255; 1 << 20]).unwrap();
        verify(&s);
        assert_eq!(s.memory_usage().value_bytes, 1 << 20);
        for i in 0..200u16 {
            assert!(s.delete(&i.to_le_bytes()));
            verify(&s);
        }
        assert!(s.delete(b""));
        assert!(!s.delete(b""));
        verify(&s);
        assert!(s.memory_usage().map_bytes > 0);
        assert_eq!(other.memory_usage(), empty);
    }
}
