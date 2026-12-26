//! The hand is a lower bound in insertion order. Removing a key leaves no
//! tombstone here, even when the hand was pointing directly at that key.
use super::{BATCH, Relaxed, Shard, WriteError, wheel};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum EvictionPolicy {
    #[default]
    NoEviction,
    Sieve(SieveReserve),
    Lru,
}

/// Thousandths of a percentage point. Parse percentages without a percent sign.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SieveReserve(u32);

const SCALE: u128 = 100_000;

impl Default for SieveReserve {
    fn default() -> Self {
        Self(12_500)
    }
}

impl std::str::FromStr for SieveReserve {
    type Err = &'static str;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        const INVALID: &str = "expected 0 to 99.999 with up to three decimal places";
        let (whole, fraction) = match input.split_once(['.', ',']) {
            Some((_, "")) => return Err(INVALID),
            Some(parts) => parts,
            None => (input, ""),
        };
        if whole.is_empty()
            || fraction.len() > 3
            || !whole
                .bytes()
                .chain(fraction.bytes())
                .all(|b| b.is_ascii_digit())
        {
            return Err(INVALID);
        }
        let percent = whole.parse::<u32>().map_err(|_| INVALID)?;
        if percent >= 100 {
            return Err(INVALID);
        }
        let mut units = percent * 1000;
        for (digit, weight) in fraction.bytes().zip([100, 10, 1]) {
            units += u32::from(digit - b'0') * weight;
        }
        Ok(Self(units))
    }
}

#[derive(Default)]
pub(super) struct Sieve {
    order: BTreeMap<u64, Arc<[u8]>>,
    last: u64,
    hand: u64,
}

#[derive(Default)]
pub(super) struct Headroom {
    reserve: SieveReserve,
    // Derived from a fresh table. Tombstones can lower reported capacity
    // during churn without changing the allocated layout.
    row_limit: usize,
}

const HEADROOM_THRESHOLD: usize = 128;

pub(super) const INDEX_BYTES: usize = size_of::<(u64, Arc<[u8]>)>();

impl Headroom {
    pub(super) fn new(reserve: SieveReserve) -> Self {
        Self {
            reserve,
            ..Self::default()
        }
    }

    pub(super) fn table_changed(&mut self, capacity: usize) {
        // Count whole reserved slots. Keep small tables unrestricted and
        // avoid lowering the usable row limit when crossing the threshold.
        let slots = (capacity as u128 * u128::from(self.reserve.0) / SCALE) as usize;
        self.row_limit = (capacity - slots).max(HEADROOM_THRESHOLD - 1).min(capacity);
    }

    pub(super) fn spare(&self, count: usize) -> usize {
        self.row_limit.saturating_sub(count)
    }

    pub(super) fn at_limit(&self, count: usize) -> bool {
        count >= self.row_limit
    }

    pub(super) fn reservation(&self, count: usize) -> Result<usize, WriteError> {
        if count < HEADROOM_THRESHOLD {
            return Ok(count);
        }
        // Smallest capacity c with ceil(c * usable / SCALE) >= count.
        // Widen before multiplying and reject unrepresentable layouts.
        let usable = SCALE - u128::from(self.reserve.0);
        let required = (count - 1) as u128 * SCALE / usable + 1;
        usize::try_from(required).map_err(|_| WriteError::OutOfMemory)
    }
}

impl Sieve {
    pub(super) fn insert(&mut self, key: Arc<[u8]>) -> u64 {
        // Admission checks for exhaustion before any live victim is removed.
        self.last += 1;
        self.order.insert(self.last, key);
        self.last
    }

    pub(super) fn remove(&mut self, id: u64) {
        self.order.remove(&id).expect("indexed entry");
    }

    pub(super) fn can_insert(&self, count: u64) -> bool {
        self.last.checked_add(count).is_some()
    }

    pub(super) fn bytes(&self) -> usize {
        super::accounting::layout::<(u64, Arc<[u8]>)>(self.order.len())
    }
}

#[derive(Default)]
pub(super) struct Victims {
    pub keys: Vec<Arc<[u8]>>,
    pub bytes: usize,
}

impl Victims {
    fn select(&mut self, key: &Arc<[u8]>, row: &super::Entry) {
        self.bytes += row.charge(key.len());
        self.keys.push(Arc::clone(key));
    }
}

impl Shard {
    /// Plan before deleting. A short scan can age hits and advance the hand
    /// even on OOM, so retries make progress through a long run of hot keys.
    pub(super) fn victims(
        &mut self,
        protected: &[&[u8]],
        minimum: usize,
        needed: usize,
    ) -> Result<Victims, WriteError> {
        let index = match &mut self.index {
            super::Index::Sieve(index) => index,
            super::Index::Lru(index) => {
                return index
                    .get_mut()
                    .victims(&self.entries, protected, minimum, needed);
            }
            super::Index::None => return Err(WriteError::OutOfMemory),
        };
        let mut victims = Victims::default();
        let mut second = Vec::new();
        let mut work = BATCH;
        let start = index.hand;
        let newest = index
            .order
            .last_key_value()
            .ok_or(WriteError::OutOfMemory)?
            .0;
        let after = |id: u64| if id == *newest { 0 } else { id + 1 };
        let forward = index.order.range(start..).chain(index.order.range(..start));
        // First pass in FIFO order from the hand. Replay only the entries
        // given a second chance, and only after a complete revolution.
        for (id, key) in forward {
            if work == 0 {
                return Err(WriteError::OutOfMemory);
            }
            work -= 1;
            index.hand = after(*id);
            if protected.contains(&key.as_ref()) {
                continue;
            }
            let row = &self.entries[key];
            if row.visited.load(Relaxed) {
                row.visited.store(false, Relaxed);
                second.push((*id, key));
                continue;
            }
            victims.select(key, row);
            if victims.keys.len() >= minimum && victims.bytes >= needed {
                return Ok(victims);
            }
        }
        for (id, key) in second.into_iter().take(work) {
            index.hand = after(id);
            victims.select(key, &self.entries[key]);
            if victims.keys.len() >= minimum && victims.bytes >= needed {
                return Ok(victims);
            }
        }
        Err(WriteError::OutOfMemory)
    }
}

impl super::Entry {
    pub(super) fn charge(&self, key_len: usize) -> usize {
        self.removable_bytes(key_len) + INDEX_BYTES
    }

    pub(super) fn removable_bytes(&self, key_len: usize) -> usize {
        let event = self.deadline.map_or(0, |_| wheel::event_bytes(key_len));
        key_len + self.value.len() + event + super::accounting::KEY_HEADER
    }
}

#[cfg(test)]
mod tests;
