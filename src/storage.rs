//! Binary in-memory storage for a single worker.
mod accounting;
mod budget;
mod lru;
mod sieve;
mod wheel;
pub use accounting::MemoryUsage;
use accounting::{Payload, add, sub};
pub use budget::{DEFAULT_STORAGE_BYTES, WriteError};
pub use sieve::{EvictionPolicy, SieveReserve};

use bytes::Bytes;
use hashbrown::{HashMap, hash_map::EntryRef};
use std::{
    cell::RefCell,
    hash::RandomState,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::time::Instant;
use wheel::Wheel;

pub const DEFAULT_TICK: Duration = Duration::from_millis(10);
pub(crate) const BATCH: usize = 128;

/// SET tests logical existence on the owner, including lazy expiration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SetCondition {
    Always,
    IfAbsent,
    IfPresent,
}

struct Entry {
    // SIEVE insertion ID or dense LRU slot.
    sequence: u64,
    // Keep shared reads possible without synchronizing payloads. Only
    // the owner with exclusive shard access can consume a second chance.
    visited: AtomicBool,
    value: Bytes,
    deadline: Option<Instant>,
}

impl Entry {
    fn live(&self, now: Instant) -> bool {
        self.deadline.is_none_or(|d| d > now)
    }
}

enum Index {
    None,
    Sieve(sieve::Sieve),
    Lru(RefCell<lru::Lru>),
}

impl Index {
    fn remove(&mut self, id: u64, entries: &mut budget::Table) {
        match self {
            Self::None => {}
            Self::Sieve(index) => index.remove(id),
            Self::Lru(index) => index.get_mut().remove(id, entries),
        }
    }

    fn row_bytes(&self) -> usize {
        // LRU slot allocation survives removal and is charged separately.
        if matches!(self, Self::Sieve(_)) {
            sieve::INDEX_BYTES
        } else {
            0
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct Counters {
    pub hits: u64,
    pub misses: u64,
    pub expired: u64,
    pub evicted: u64,
}

/// An independent collection of binary entries with a fixed storage budget.
pub struct Shard {
    pub(crate) counters: std::cell::Cell<Counters>,
    entries: HashMap<Arc<[u8]>, Entry, RandomState>,
    index: Index,
    headroom: Option<sieve::Headroom>,
    budget: usize,
    rejected_layout: Option<(usize, usize)>,
    payload: Payload,
    wheel: Wheel,
}

impl Default for Shard {
    fn default() -> Self {
        Self::with_tick(DEFAULT_TICK)
    }
}

impl Shard {
    pub fn new() -> Self {
        Self::default()
    }

    pub(crate) fn with_tick(tick: Duration) -> Self {
        Self {
            counters: Default::default(),
            index: Index::None,
            headroom: None,
            entries: HashMap::with_hasher(RandomState::new()),
            budget: DEFAULT_STORAGE_BYTES,
            rejected_layout: None,
            payload: Payload::default(),
            wheel: Wheel::new(tick),
        }
    }

    pub fn set(&mut self, key: &[u8], value: &[u8]) -> Result<(), WriteError> {
        self.write(key, value, SetCondition::Always, None)
            .map(|_| ())
    }

    /// Ok(false) leaves the entry and wheel intact.
    pub fn set_with_options(
        &mut self,
        key: &[u8],
        value: Bytes,
        condition: SetCondition,
        ttl: Option<Duration>,
    ) -> Result<bool, WriteError> {
        self.write(key, &value, condition, ttl)
    }

    fn write(
        &mut self,
        key: &[u8],
        value: &[u8],
        condition: SetCondition,
        ttl: Option<Duration>,
    ) -> Result<bool, WriteError> {
        let now = Instant::now();
        let deadline = match ttl {
            Some(Duration::ZERO) => return Err(WriteError::InvalidExpiration),
            Some(t) => Some(now.checked_add(t).ok_or(WriteError::InvalidExpiration)?),
            None => None,
        };
        if condition != SetCondition::Always {
            let live = self.entries.get(key).is_some_and(|e| e.live(now));
            if (condition == SetCondition::IfAbsent && live)
                || (condition == SetCondition::IfPresent && !live)
            {
                return Ok(false);
            }
        }
        let projected = self.admit(key, value.len(), deadline.is_some(), now)?;
        self.install(key, value, deadline, now);
        debug_assert_eq!(self.memory_usage().accounted_bytes, projected);
        Ok(true)
    }

    fn install(&mut self, key: &[u8], value: &[u8], deadline: Option<Instant>, now: Instant) {
        // A caller's Bytes may be a tiny slice of an arbitrarily large buffer.
        let compact = Bytes::copy_from_slice(value);
        match self.entries.entry_ref(key) {
            EntryRef::Occupied(mut entry) => {
                let row = entry.get_mut();
                if !row.live(now) {
                    let mut c = self.counters.get();
                    c.expired += 1;
                    self.counters.set(c);
                }
                self.payload.values = sub(self.payload.values, row.value.len());
                if let Some(old) = row.deadline {
                    self.wheel.cancel(old, key);
                }
                // A live SIEVE update keeps its place. An expired row represents
                // a new insertion even if the wheel has not reached it yet.
                if let Index::Lru(index) = &mut self.index {
                    index.get_mut().touch(row.sequence);
                } else if let Index::Sieve(index) = &mut self.index {
                    if !row.live(now) {
                        index.remove(row.sequence);
                        let id = index.insert(Arc::clone(entry.key()));
                        entry.get_mut().sequence = id;
                        entry.get_mut().visited.store(false, Relaxed);
                    } else {
                        row.visited.store(true, Relaxed);
                    }
                }
                let row = entry.get_mut();
                row.value = compact;
                row.deadline = deadline;
            }
            EntryRef::Vacant(entry) => {
                let owned: Arc<[u8]> = Arc::from(key);
                let sequence = match &mut self.index {
                    Index::None => 0,
                    Index::Sieve(index) => index.insert(owned.clone()),
                    Index::Lru(index) => index.get_mut().insert(owned.clone()),
                };
                entry.insert_with_key(
                    owned,
                    Entry {
                        sequence,
                        visited: AtomicBool::new(false),
                        value: compact,
                        deadline,
                    },
                );
                self.payload.keys = add(self.payload.keys, key.len());
            }
        }
        self.payload.values = add(self.payload.values, value.len());
        if let Some(at) = deadline {
            self.wheel.schedule(at, key);
        }
    }

    pub fn get(&self, key: &[u8]) -> Option<&Bytes> {
        self.get_at(key, Instant::now())
    }

    pub(crate) fn live_len(&self, key: &[u8], now: Instant) -> usize {
        self.entries
            .get(key)
            .filter(|e| e.live(now))
            .map_or(0, |e| e.value.len())
    }

    pub(crate) fn get_at(&self, key: &[u8], now: Instant) -> Option<&Bytes> {
        let mut counts = self.counters.get();
        let Some(entry) = self.entries.get(key).filter(|e| e.live(now)) else {
            counts.misses += 1;
            self.counters.set(counts);
            return None;
        };
        counts.hits += 1;
        self.counters.set(counts);
        match &self.index {
            Index::None => {}
            Index::Sieve(_) => entry.visited.store(true, Relaxed),
            Index::Lru(index) => index.borrow_mut().touch(entry.sequence),
        }
        Some(&entry.value)
    }

    pub fn exists(&self, key: &[u8]) -> bool {
        self.get(key).is_some()
    }

    fn removed(&self, expired: bool) {
        let mut c = self.counters.get();
        if expired {
            c.expired += 1;
        } else {
            c.evicted += 1;
        }
        self.counters.set(c);
    }

    pub fn delete(&mut self, key: &[u8]) -> bool {
        self.delete_at(key, Instant::now())
    }

    pub(crate) fn delete_at(&mut self, key: &[u8], now: Instant) -> bool {
        let Some(old) = self.entries.remove(key) else {
            return false;
        };
        self.index.remove(old.sequence, &mut self.entries);
        self.payload.remove(key, &old);
        let live = old.live(now);
        if !live {
            self.removed(true);
        }
        if let Some(at) = old.deadline {
            self.wheel.cancel(at, key);
        }
        live
    }

    pub(crate) fn change_ttl(
        &mut self,
        key: &[u8],
        ttl: Option<Duration>,
    ) -> Result<bool, WriteError> {
        if ttl == Some(Duration::ZERO) {
            return Ok(self.delete(key));
        }
        let now = Instant::now();
        let deadline = match ttl {
            Some(t) => Some(now.checked_add(t).ok_or(WriteError::InvalidExpiration)?),
            None => None,
        };
        let Some(entry) = self.entries.get(key).filter(|e| e.live(now)) else {
            return Ok(false);
        };
        if entry.deadline.is_none() && deadline.is_none() {
            return Ok(false);
        }
        let projected = self.admit(key, entry.value.len(), deadline.is_some(), now)?;
        let entry = self.entries.get_mut(key).expect("live at admission");
        if let Some(old) = entry.deadline {
            self.wheel.cancel(old, key);
        }
        entry.deadline = deadline;
        if let Some(at) = deadline {
            self.wheel.schedule(at, key);
        }
        debug_assert_eq!(self.memory_usage().accounted_bytes, projected);
        Ok(true)
    }

    /// Redis sentinel values distinguish a missing key from a persistent one.
    pub(crate) fn ttl(&self, key: &[u8], millis: bool) -> i64 {
        let now = Instant::now();
        let Some(entry) = self.entries.get(key).filter(|e| e.live(now)) else {
            return -2;
        };
        let Some(at) = entry.deadline else { return -1 };
        let ms = at.duration_since(now).as_millis();
        let n = if millis { ms } else { (ms + 500) / 1000 };
        i64::try_from(n).unwrap_or(i64::MAX)
    }

    pub(crate) fn reclaim(&mut self) -> usize {
        self.reclaim_at(Instant::now())
    }
    fn reclaim_at(&mut self, now: Instant) -> usize {
        self.wheel.advance(now, BATCH, |at, key| {
            if self
                .entries
                .get(key)
                .is_some_and(|entry| entry.deadline == Some(at))
            {
                let old = self.entries.remove(key).expect("matched deadline");
                self.index.remove(old.sequence, &mut self.entries);
                self.payload.remove(key, &old);
                let mut counts = self.counters.get();
                counts.expired += 1;
                self.counters.set(counts);
            }
        })
    }

    /// Physical entries, including expired items awaiting reclamation.
    pub fn len(&self) -> usize {
        self.entries.len()
    }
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
        shard.set(b"key", b"value").unwrap();
        assert_eq!(shard.get(b"key").unwrap().as_ref(), b"value");
        assert!(shard.exists(b"key"));
        assert_eq!(shard.get(b"missing"), None);
        assert!(!shard.exists(b"missing"));
    }

    #[test]
    fn overwrite_keeps_key_allocation_and_count() {
        let mut shard = Shard::new();
        shard.set(b"k", b"first").unwrap();
        let original = shard.entries.keys().next().unwrap().as_ptr();
        shard.set(b"k", b"second").unwrap();
        assert_eq!(shard.entries.keys().next().unwrap().as_ptr(), original);
        assert_eq!(shard.len(), 1);
        assert_eq!(shard.get(b"k").unwrap().as_ref(), b"second");
    }

    #[test]
    fn delete_changes_count_only_for_present_keys() {
        let mut shard = Shard::new();
        shard.set(b"a", b"1").unwrap();
        shard.set(b"b", b"2").unwrap();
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
        shard.set(&buffer[..2], &buffer[2..4]).unwrap();
        buffer.fill(1);
        assert_eq!(shard.get(&[255, 0]).unwrap().as_ref(), &[0, 254]);
        assert!(!shard.exists(&[255]));
    }

    #[test]
    fn empty_key_and_value_are_present() {
        let mut shard = Shard::new();
        shard.set(b"", b"").unwrap();
        assert!(shard.exists(b""));
        assert!(shard.get(b"").unwrap().is_empty());
        assert!(!shard.is_empty());
    }

    #[test]
    fn preserves_large_web_content() {
        let mut shard = Shard::new();
        let page = b"<p>BeeCache</p>\n".repeat(65536);
        shard.set(b"/index.html", &page).unwrap();
        assert_eq!(shard.get(b"/index.html").unwrap().as_ref(), page);
    }

    #[test]
    fn shards_own_independent_entries() {
        let mut first = Shard::new();
        let mut second = Shard::new();
        first.set(b"k", b"a").unwrap();
        assert!(!second.exists(b"k"));
        second.set(b"k", b"b").unwrap();
        assert!(first.delete(b"k"));
        assert_eq!(second.get(b"k").unwrap().as_ref(), b"b");
    }
}

#[cfg(test)]
mod expiration_tests {
    use super::accounting::verify;
    use super::*;
    use tokio::time::advance;

    #[test]
    fn accounting_across_deadlines() {
        use SetCondition::{IfAbsent, IfPresent};
        paused(async {
            let mut s = Shard::new();
            let key = b"binary\x00\xff";
            let tick = Duration::from_millis(10);
            let ttl = Some(tick);
            let v = Bytes::from_static(b"old");
            let initial = s.memory_usage();
            assert_eq!(
                s.set_with_options(key, v.clone(), IfPresent, ttl),
                Ok(false)
            );
            assert_eq!(s.memory_usage(), initial);
            assert_eq!(s.set_with_options(key, v.clone(), IfAbsent, ttl), Ok(true));
            verify(&s);
            let live = s.memory_usage();
            assert_eq!(live.events, 1);
            assert_eq!(
                s.set_with_options(key, Bytes::new(), IfAbsent, None),
                Ok(false)
            );
            assert_eq!(
                s.set_with_options(key, Bytes::new(), IfPresent, Some(Duration::ZERO)),
                Err(WriteError::InvalidExpiration)
            );
            assert_eq!(s.memory_usage(), live);
            for i in 1..=64 {
                assert_eq!(s.change_ttl(key, Some(tick * i)), Ok(true));
                verify(&s);
                assert_eq!(s.memory_usage(), live);
            }
            assert_eq!(s.change_ttl(key, None), Ok(true));
            verify(&s);
            assert_eq!(s.memory_usage().events, 0);
            assert_eq!(
                s.set_with_options(key, Bytes::new(), IfPresent, ttl),
                Ok(true)
            );
            verify(&s);
            let before = s.memory_usage();
            advance(tick).await;
            assert!(!s.exists(key));
            assert_eq!(
                s.set_with_options(key, v.clone(), IfPresent, None),
                Ok(false)
            );
            assert_eq!(s.change_ttl(key, None), Ok(false));
            assert_eq!(s.memory_usage(), before);
            verify(&s);
            assert_eq!(s.set_with_options(key, v, IfAbsent, ttl), Ok(true));
            verify(&s);
            assert_eq!(s.reclaim(), 0);
            advance(tick).await;
            assert_eq!(s.reclaim(), 1);
            assert_eq!(s.reclaim(), 0);
            verify(&s);
            assert!(s.is_empty());
            s.set(key, b"x").unwrap();
            s.change_ttl(key, ttl).unwrap();
            assert_eq!(s.change_ttl(key, Some(Duration::ZERO)), Ok(true));
            verify(&s);
            s.set(key, b"x").unwrap();
            s.change_ttl(key, ttl).unwrap();
            advance(tick).await;
            assert!(!s.delete(key));
            verify(&s);
        });
    }

    #[test]
    fn accounting_retires_only_existing_events() {
        paused(async {
            let mut s = Shard::new();
            s.set(b"k", b"replacement").unwrap();
            let before = s.memory_usage();
            let at = Instant::now() + DEFAULT_TICK;
            for _ in 0..2 {
                s.wheel.schedule(at, b"k");
                verify(&s);
            }
            assert_eq!(s.memory_usage().events, 1);
            advance(DEFAULT_TICK).await;
            assert_eq!(s.reclaim(), 1);
            s.wheel.cancel(at, b"k");
            verify(&s);
            assert_eq!(s.memory_usage(), before);
            assert!(s.exists(b"k"));
        });
    }

    fn paused(test: impl Future<Output = ()>) {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .unwrap()
            .block_on(test);
    }

    #[test]
    fn conditional_write_observes_deadline_before_cleanup() {
        use SetCondition::{IfAbsent, IfPresent};
        paused(async {
            let mut s = Shard::new();
            let key = b"k";
            let old = Bytes::from_static(b"old");
            let new = Bytes::from_static(b"new");
            let ttl = Some(Duration::from_millis(100));
            assert_eq!(
                s.set_with_options(key, old.clone(), IfPresent, ttl),
                Ok(false)
            );
            assert!(s.is_empty());
            assert_eq!(s.wheel.len(), 0);
            assert_eq!(
                s.set_with_options(key, old.clone(), IfAbsent, ttl),
                Ok(true)
            );
            advance(Duration::from_millis(99)).await;
            assert_eq!(
                s.set_with_options(key, new.clone(), IfAbsent, ttl),
                Ok(false)
            );
            assert_eq!(s.get(key), Some(&old));
            assert_eq!(s.ttl(key, true), 1);
            assert_eq!(s.wheel.len(), 1);
            advance(Duration::from_millis(1)).await;
            assert_eq!(s.len(), 1);
            assert_eq!(
                s.set_with_options(key, new.clone(), IfPresent, ttl),
                Ok(false)
            );
            assert_eq!(
                s.set_with_options(key, new.clone(), IfAbsent, ttl),
                Ok(true)
            );
            assert_eq!(s.wheel.len(), 1);
            s.reclaim();
            assert_eq!(s.get(key), Some(&new));
            assert_eq!(s.ttl(key, true), 100);
            assert_eq!(
                s.set_with_options(key, old.clone(), IfPresent, None),
                Ok(true)
            );
            assert_eq!(s.wheel.len(), 0);
            advance(Duration::from_millis(100)).await;
            s.reclaim();
            assert_eq!(s.get(key), Some(&old));
            assert_eq!(s.ttl(key, true), -1);
        });
    }

    #[test]
    fn deadline_boundary_is_independent_of_cleanup() {
        paused(async {
            let mut s = Shard::new();
            for key in [b"a", b"b"] {
                s.set_with_options(
                    key,
                    Bytes::new(),
                    SetCondition::Always,
                    Some(Duration::from_millis(1500)),
                )
                .unwrap();
            }
            assert_eq!(s.ttl(b"a", false), 2);
            assert_eq!(s.ttl(b"a", true), 1500);
            advance(Duration::from_millis(1499)).await;
            assert!(s.exists(b"a"));
            assert_eq!(s.ttl(b"a", true), 1);
            assert_eq!(s.ttl(b"a", false), 0);
            advance(Duration::from_millis(1)).await;
            assert_eq!(s.len(), 2);
            assert!(!s.exists(b"a"));
            assert!(s.get(b"a").is_none());
            assert_eq!(s.ttl(b"a", true), -2);
            assert_eq!(s.change_ttl(b"a", None), Ok(false));
            assert_eq!(s.change_ttl(b"a", Some(Duration::from_secs(1))), Ok(false));
            assert!(!s.delete(b"b"));
            s.set(b"a", b"new").unwrap();
            s.reclaim();
            assert_eq!(s.get(b"a").unwrap(), &b"new"[..]);
            assert_eq!(s.wheel.len(), 0);
        });
    }

    #[test]
    fn renewal_persistence_and_overwrite_cancel_old_events() {
        paused(async {
            let mut s = Shard::new();
            let short = Duration::from_millis(10);
            for k in [b"a", b"b", b"c", b"d"] {
                s.set_with_options(k, Bytes::new(), SetCondition::Always, Some(short))
                    .unwrap();
            }
            for t in 11..=1000 {
                assert_eq!(s.change_ttl(b"a", Some(Duration::from_millis(t))), Ok(true));
                assert_eq!(s.wheel.len(), 4);
            }
            assert_eq!(s.change_ttl(b"b", None), Ok(true));
            s.set(b"c", b"new").unwrap();
            assert!(s.delete(b"d"));
            assert_eq!(s.wheel.len(), 1);
            advance(short).await;
            assert_eq!(s.reclaim(), 0);
            assert_eq!(s.ttl(b"a", true), 990);
            assert_eq!(s.ttl(b"b", true), -1);
            assert_eq!(s.ttl(b"c", true), -1);
            assert_eq!(s.change_ttl(b"a", Some(short)), Ok(true));
            advance(short).await;
            assert_eq!(s.reclaim(), 1);
            assert_eq!(s.len(), 2);
            assert_eq!(s.wheel.len(), 0);
        });
    }

    #[test]
    fn bounded_batches_wrap_and_catch_up() {
        paused(async {
            let mut s = Shard::with_tick(Duration::from_millis(1));
            for n in 0..BATCH + 5 {
                s.set_with_options(
                    &n.to_le_bytes(),
                    Bytes::new(),
                    SetCondition::Always,
                    Some(Duration::from_millis(1)),
                )
                .unwrap();
            }
            s.set_with_options(
                b"long",
                Bytes::new(),
                SetCondition::Always,
                Some(Duration::from_millis(513)),
            )
            .unwrap();
            advance(Duration::from_millis(1)).await;
            assert_eq!(s.reclaim(), BATCH);
            verify(&s);
            advance(Duration::from_millis(1)).await;
            assert_eq!(s.reclaim(), 5);
            assert!(s.exists(b"long"));
            advance(Duration::from_secs(60)).await;
            assert_eq!(s.reclaim(), 1);
            assert!(s.is_empty());
        });
    }
}

#[test]
fn telemetry_counts_hits_misses_expiry_and_eviction() {
    let mut s = Shard::with_policy(DEFAULT_STORAGE_BYTES, EvictionPolicy::Lru).unwrap();
    s.set(b"k", b"v").unwrap();
    s.budget = s.memory_usage().accounted_bytes;
    assert!(s.exists(b"k"));
    assert!(!s.exists(b"z"));
    s.set(b"a", b"x").unwrap();
    s.budget = DEFAULT_STORAGE_BYTES;
    s.change_ttl(b"a", Some(Duration::from_secs(1))).unwrap();
    let now = Instant::now() + Duration::from_secs(2);
    assert!(s.get_at(b"a", now).is_none());
    assert!(!s.delete_at(b"a", now));
    let c = s.counters.get();
    assert_eq!((c.hits, c.misses, c.expired, c.evicted), (1, 2, 1, 1));
}
