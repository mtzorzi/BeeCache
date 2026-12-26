use super::*;

pub const DEFAULT_STORAGE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum WriteError {
    InvalidExpiration,
    OutOfMemory,
}

pub(super) type Table = HashMap<Arc<[u8]>, Entry, RandomState>;

struct Projection {
    bytes: usize,
    replacement: Option<Table>,
    nodes: Option<Vec<lru::Node>>,
}

fn reserve_table(hasher: RandomState, count: usize) -> Result<Table, WriteError> {
    let mut next = Table::with_hasher(hasher);
    next.try_reserve(count)
        .map_err(|_| WriteError::OutOfMemory)?;
    Ok(next)
}

impl Shard {
    pub fn with_budget(bytes: usize) -> Option<Self> {
        Self::with_policy(bytes, EvictionPolicy::NoEviction)
    }

    pub fn with_policy(bytes: usize, policy: EvictionPolicy) -> Option<Self> {
        Self::configured(DEFAULT_TICK, bytes, policy)
    }

    pub(crate) fn configured(tick: Duration, bytes: usize, policy: EvictionPolicy) -> Option<Self> {
        let mut shard = Self::with_tick(tick);
        shard.budget = bytes;
        match policy {
            EvictionPolicy::NoEviction => {}
            EvictionPolicy::Sieve(reserve) => {
                shard.index = Index::Sieve(sieve::Sieve::default());
                shard.headroom = Some(sieve::Headroom::new(reserve));
            }
            EvictionPolicy::Lru => {
                shard.index = Index::Lru(RefCell::new(lru::Lru::new()));
                shard.headroom = Some(sieve::Headroom::default());
            }
        }
        (shard.memory_usage().accounted_bytes <= bytes).then_some(shard)
    }

    pub fn budget_bytes(&self) -> usize {
        self.budget
    }

    // SET replaces a complete row. EXPIRE supplies the existing value length.
    pub(super) fn admit(
        &mut self,
        key: &[u8],
        value_len: usize,
        expires: bool,
        now: Instant,
    ) -> Result<usize, WriteError> {
        if matches!(&self.index, Index::Sieve(index) if !index.can_insert())
            && !self.entries.get(key).is_some_and(|row| row.live(now))
        {
            return Err(WriteError::OutOfMemory);
        }
        if let Some(projected) = self.project(key, value_len, expires)? {
            return Ok(self.commit_layout(projected));
        }
        let reclaimed = self.reclaim_at(now);
        if reclaimed != 0
            && let Some(projected) = self.project(key, value_len, expires)?
        {
            return Ok(self.commit_layout(projected));
        }
        // A saturated wheel batch may have more expired rows to reclaim.
        if matches!(self.index, Index::None) || reclaimed == BATCH {
            return Err(WriteError::OutOfMemory);
        }
        self.evict_for(key, value_len, expires)
    }

    fn reservation(&self, rows: usize) -> Result<usize, WriteError> {
        self.headroom
            .as_ref()
            .map_or(Ok(rows), |index| index.reservation(rows))
    }

    fn evict_for(
        &mut self,
        key: &[u8],
        value_len: usize,
        expires: bool,
    ) -> Result<usize, WriteError> {
        let total = self.projected_bytes(key, value_len, expires)?;
        let map = self.entries.allocation_size();
        let usage = self.memory_usage();
        let retained = if matches!(self.index, Index::Lru(_)) {
            usage.eviction_index_bytes
        } else {
            0
        };
        let fixed = size_of::<Shard>() + usage.wheel_slot_bytes + map + retained;
        let needed = total.saturating_sub(self.budget);
        let target = self.entries.get(key);
        let protected = target.map_or(0, |row| {
            row.removable_bytes(key.len()) + self.index.row_bytes()
        });
        if needed > usage.accounted_bytes - fixed - protected {
            return Err(WriteError::OutOfMemory);
        }
        // Even with enough payload space a full table needs a free slot.
        let full = target.is_none() && self.entries.len() == self.entries.capacity();
        let victims = self.victims(key, needed)?;
        let mut bytes = total - victims.bytes;
        // A removal can leave a tombstone instead of usable capacity.
        // Reserve a fallback before removing anything in that case.
        let fallback = if full {
            let count = self.entries.len() - victims.keys.len() + 1;
            let table = reserve_table(self.entries.hasher().clone(), self.reservation(count)?)?;
            if table.allocation_size() > self.budget - (bytes - map) {
                return Err(WriteError::OutOfMemory);
            }
            Some(table)
        } else {
            None
        };
        for victim in victims.keys {
            self.delete(&victim);
        }
        if let Some(table) = fallback
            && self.entries.len() == self.entries.capacity()
        {
            bytes = bytes - map + table.allocation_size();
            return Ok(self.commit_layout(Projection {
                bytes,
                replacement: Some(table),
                nodes: None,
            }));
        }
        Ok(bytes)
    }

    fn commit_layout(&mut self, projected: Projection) -> usize {
        if let Some(mut nodes) = projected.nodes {
            let Index::Lru(index) = &mut self.index else {
                unreachable!()
            };
            nodes.append(&mut index.get_mut().nodes);
            index.get_mut().nodes = nodes;
            self.rejected_layout = None;
        }
        if let Some(mut next) = projected.replacement {
            for (k, v) in self.entries.drain() {
                next.insert(k, v);
            }
            if let Some(index) = &mut self.headroom {
                index.table_changed(next.capacity());
            }
            self.entries = next;
        }
        projected.bytes
    }

    fn projected_bytes(
        &self,
        key: &[u8],
        value_len: usize,
        expires: bool,
    ) -> Result<usize, WriteError> {
        let old = self.entries.get(key);
        let mut total = self.memory_usage().accounted_bytes;
        if let Some(row) = old {
            total -= row.value.len();
            if row.deadline.is_some() {
                total -= wheel::event_bytes(key.len());
            }
        } else {
            total = total
                .checked_add(key.len())
                .and_then(|n| n.checked_add(accounting::KEY_HEADER))
                .and_then(|n| n.checked_add(self.index.row_bytes()))
                .ok_or(WriteError::OutOfMemory)?;
        }
        total = total
            .checked_add(value_len)
            .ok_or(WriteError::OutOfMemory)?;
        if expires {
            total = total
                .checked_add(wheel::event_bytes(key.len()))
                .ok_or(WriteError::OutOfMemory)?;
        }
        Ok(total)
    }

    fn project(
        &mut self,
        key: &[u8],
        value_len: usize,
        expires: bool,
    ) -> Result<Option<Projection>, WriteError> {
        let total = self.projected_bytes(key, value_len, expires)?;
        if total > self.budget {
            return Ok(None);
        }
        let spare = self.entries.len() < self.entries.capacity()
            && !self
                .headroom
                .as_ref()
                .is_some_and(|index| index.at_limit(self.entries.len()));
        if spare || self.entries.contains_key(key) {
            return Ok(Some(Projection {
                bytes: total,
                replacement: None,
                nodes: None,
            }));
        }
        let count = self.reservation(self.entries.len() + 1)?;
        let base = total - self.entries.allocation_size();
        // Reject impossible layouts before allocating even a temporary table.
        if count > (self.budget - base) / size_of::<(Arc<[u8]>, Entry)>() {
            return Ok(None);
        }
        // Fresh tables of the same type and requested count have the same layout.
        // Remember only a measured rejection, never a reservation failure.
        if self
            .rejected_layout
            .is_some_and(|(n, bytes)| n == count && bytes > self.budget - base)
        {
            return Ok(None);
        }
        let Ok(next) = reserve_table(self.entries.hasher().clone(), count) else {
            return Ok(None);
        };
        if next.allocation_size() > self.budget - base {
            self.rejected_layout = Some((count, next.allocation_size()));
            return Ok(None);
        }
        let mut bytes = base + next.allocation_size();
        let mut nodes = None;
        if let Index::Lru(index) = &mut self.index {
            let lru = index.get_mut();
            if next.capacity() > lru.nodes.capacity() {
                // Preflight the new backing store before changing either index.
                let without_slots = bytes - lru.bytes();
                let available = self.budget - without_slots;
                if next.capacity() > available / size_of::<lru::Node>() {
                    // Base already includes the retained slots. Cache only the extra cost.
                    self.rejected_layout = next
                        .capacity()
                        .checked_mul(size_of::<lru::Node>())
                        .and_then(|cost| next.allocation_size().checked_add(cost - lru.bytes()))
                        .map(|required| (count, required));
                    return Ok(None);
                }
                let mut slots = Vec::<lru::Node>::new();
                if slots.try_reserve_exact(next.capacity()).is_err()
                    || slots.capacity() > available / size_of::<lru::Node>()
                {
                    return Ok(None);
                }
                bytes = without_slots + slots.capacity() * size_of::<lru::Node>();
                nodes = Some(slots);
            }
        }
        Ok(Some(Projection {
            bytes,
            replacement: Some(next),
            nodes,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::super::accounting::verify;
    use super::*;
    use SetCondition::*;
    use WriteError::OutOfMemory;
    use tokio::time::advance;

    fn check(s: &Shard) {
        verify(s);
        assert!(s.memory_usage().accounted_bytes <= s.budget_bytes());
    }

    #[test]
    fn minimum_and_failed_reservation() {
        let min = Shard::new().memory_usage().accounted_bytes;
        assert!(Shard::with_budget(min - 1).is_none());
        let mut s = Shard::with_budget(min).unwrap();
        assert_eq!(s.set(b"", b""), Err(OutOfMemory));
        assert!(matches!(
            reserve_table(RandomState::new(), usize::MAX),
            Err(OutOfMemory)
        ));
        check(&s);
    }

    #[test]
    fn exact_limit_replacement_and_delete() {
        let mut probe = Shard::new();
        probe.set(b"k", b"abc").unwrap();
        let limit = probe.memory_usage().accounted_bytes;
        let mut s = Shard::with_budget(limit).unwrap();
        assert_eq!(s.set(b"k", b"abcd"), Err(OutOfMemory));
        assert_eq!(s.memory_usage().map_bytes, 0);
        let predicted = s.project(b"k", 3, false).unwrap().unwrap().bytes;
        s.set(b"k", b"abc").unwrap();
        assert_eq!(s.memory_usage().accounted_bytes, predicted);
        assert_eq!(predicted, limit);
        assert_eq!(s.set(b"k", &vec![1; limit + 1]), Err(OutOfMemory));
        assert_eq!(s.change_ttl(b"k", Some(DEFAULT_TICK)), Err(OutOfMemory));
        assert_eq!(s.ttl(b"k", true), -1);
        assert_eq!(s.get(b"k").unwrap().as_ref(), b"abc");
        s.set(b"k", b"a").unwrap();
        s.set(b"k", b"ab").unwrap();
        assert_eq!(s.set(b"x", b"x"), Err(OutOfMemory));
        assert!(s.delete(b"k"));
        s.set(b"x", b"abc").unwrap();
        check(&s);
    }

    #[test]
    fn growth_is_atomic() {
        let mut probe = Shard::new();
        probe.set(&[0], b"v").unwrap();
        let n = probe.memory_usage().map_capacity as u8;
        for i in 1..=n {
            probe.set(&[i], b"v").unwrap();
        }
        let limit = probe.memory_usage().accounted_bytes;
        for bytes in [limit - 1, limit] {
            let mut s = Shard::with_budget(bytes).unwrap();
            for i in 0..n {
                s.set(&[i], b"v").unwrap();
            }
            let before = s.memory_usage();
            let result = s.set(&[n], b"v");
            if bytes == limit {
                result.unwrap();
                assert_eq!(s.memory_usage().accounted_bytes, limit);
            } else {
                assert_eq!(result, Err(OutOfMemory));
                assert_eq!(s.memory_usage(), before);
                assert_eq!(s.set(&[n], b"v"), Err(OutOfMemory));
                assert_eq!(s.memory_usage(), before);
                s.set(&[n], b"").unwrap();
                assert_eq!(s.memory_usage().accounted_bytes, limit - 1);
            }
            for i in 0..n {
                assert!(s.exists(&[i]));
            }
            check(&s);
        }
    }

    #[test]
    fn conditions_and_ttl_under_pressure() {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .unwrap()
            .block_on(async {
                let delay = Duration::from_millis(3);
                let ttl = Some(delay);
                let mut s = Shard::new();
                s.set_with_options(b"k", Bytes::from_static(b"v"), IfAbsent, ttl)
                    .unwrap();
                s.budget = s.memory_usage().accounted_bytes;
                let before = s.memory_usage();
                let large = Bytes::from(vec![0; s.budget + 1]);
                assert_eq!(
                    s.set_with_options(b"k", large.clone(), IfAbsent, None),
                    Ok(false)
                );
                assert_eq!(
                    s.set_with_options(b"x", large.clone(), IfPresent, None),
                    Ok(false)
                );
                assert_eq!(
                    s.set_with_options(b"k", large.clone(), IfPresent, Some(Duration::ZERO)),
                    Err(WriteError::InvalidExpiration)
                );
                assert_eq!(
                    s.set_with_options(b"k", large, IfPresent, None),
                    Err(OutOfMemory)
                );
                assert_eq!(s.memory_usage(), before);
                assert_eq!(s.ttl(b"k", true), 3);
                assert_eq!(s.get(b"k").unwrap().as_ref(), b"v");
                assert_eq!(s.change_ttl(b"k", Some(DEFAULT_TICK)), Ok(true));
                assert_eq!(s.change_ttl(b"k", None), Ok(true));
                assert_eq!(s.change_ttl(b"k", ttl), Ok(true));
                advance(delay).await;
                assert_eq!(
                    s.set_with_options(b"k", Bytes::new(), IfPresent, None),
                    Ok(false)
                );
                assert_eq!(s.memory_usage(), before);
                assert_eq!(
                    s.set_with_options(b"z", Bytes::from_static(b"x"), IfAbsent, ttl),
                    Ok(true)
                );
                assert_eq!(s.len(), 1);
                assert_eq!(s.memory_usage(), before);
                check(&s);
            });
    }

    #[test]
    fn pressure_reclaims_at_most_one_batch() {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .unwrap()
            .block_on(async {
                let mut s = Shard::new();
                for i in 0..BATCH + 3 {
                    s.set_with_options(&i.to_le_bytes(), Bytes::new(), Always, Some(DEFAULT_TICK))
                        .unwrap();
                }
                s.budget = s.memory_usage().accounted_bytes;
                advance(DEFAULT_TICK).await;
                assert_eq!(s.set(b"big", &vec![1; s.budget + 1]), Err(OutOfMemory));
                assert_eq!(s.len(), 3);
                check(&s);
            });
    }
}
