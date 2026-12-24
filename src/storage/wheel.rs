use super::accounting::{add, layout, sub};
use std::{collections::BTreeSet, time::Duration};
use tokio::time::Instant;

const SLOTS: usize = 256;
type Bucket = BTreeSet<(Instant, Box<[u8]>)>;

/// Round deadlines up to a tick. Absolute ordering separates revolutions
/// and avoids walking long-lived entries when their slot comes around.
pub(super) struct Wheel {
    start: Instant,
    tick: Duration,
    cursor: u128,
    events: usize,
    key_bytes: usize,
    slots: Vec<Bucket>,
}

impl Wheel {
    pub(super) fn new(tick: Duration) -> Self {
        Self {
            start: Instant::now(),
            tick,
            cursor: 1,
            events: 0,
            key_bytes: 0,
            slots: (0..SLOTS).map(|_| Bucket::new()).collect(),
        }
    }

    fn bucket(&mut self, at: Instant) -> &mut Bucket {
        let tick = at
            .duration_since(self.start)
            .as_nanos()
            .div_ceil(self.tick.as_nanos())
            .max(1);
        &mut self.slots[tick as usize % SLOTS]
    }

    pub(super) fn schedule(&mut self, at: Instant, key: &[u8]) {
        if self.bucket(at).insert((at, key.into())) {
            self.events = add(self.events, 1);
            self.key_bytes = add(self.key_bytes, key.len());
        }
    }

    pub(super) fn cancel(&mut self, at: Instant, key: &[u8]) {
        if self.bucket(at).remove(&(at, key.into())) {
            self.retire(key);
        }
    }

    fn retire(&mut self, key: &[u8]) {
        self.events = sub(self.events, 1);
        self.key_bytes = sub(self.key_bytes, key.len());
    }

    pub(super) fn usage(&self) -> (usize, usize, usize, usize) {
        (
            self.events,
            self.key_bytes,
            layout::<(Instant, Box<[u8]>)>(self.events),
            layout::<Bucket>(self.slots.capacity()),
        )
    }

    #[cfg(test)]
    pub(super) fn scan(&self) -> (usize, usize, usize, usize) {
        let events = self.slots.iter().flatten();
        (
            events.clone().count(),
            events.clone().map(|(_, k)| k.len()).sum(),
            events.map(std::mem::size_of_val).sum(),
            self.slots.capacity() * size_of::<Bucket>(),
        )
    }

    pub(super) fn advance(
        &mut self,
        now: Instant,
        budget: usize,
        mut remove: impl FnMut(Instant, &[u8]),
    ) -> usize {
        let current = now.duration_since(self.start).as_nanos() / self.tick.as_nanos();
        // After a long pause one full revolution covers every overdue slot.
        self.cursor = self.cursor.max(current.saturating_sub(SLOTS as u128 - 1));
        let mut processed = 0;
        // A deadline in the unfinished tick can already be due under pressure.
        // Inspect that bucket without advancing past its future events.
        while self.cursor <= current + 1 && processed < budget {
            let bucket = &mut self.slots[self.cursor as usize % SLOTS];
            if bucket.first().is_some_and(|(at, _)| *at <= now) {
                if let Some((at, key)) = bucket.pop_first() {
                    self.retire(&key);
                    remove(at, &key);
                    processed += 1;
                }
            } else if self.cursor > current {
                break;
            } else {
                self.cursor += 1;
            }
        }
        processed
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.slots.iter().map(Bucket::len).sum()
    }
}

pub(super) fn event_bytes(key_len: usize) -> usize {
    size_of::<(Instant, Box<[u8]>)>() + key_len
}
