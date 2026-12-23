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
    slots: Vec<Bucket>,
}

impl Wheel {
    pub(super) fn new(tick: Duration) -> Self {
        Self {
            start: Instant::now(),
            tick,
            cursor: 1,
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
        self.bucket(at).insert((at, key.into()));
    }

    pub(super) fn cancel(&mut self, at: Instant, key: &[u8]) {
        self.bucket(at).remove(&(at, key.into()));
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
        while self.cursor <= current && processed < budget {
            let bucket = &mut self.slots[self.cursor as usize % SLOTS];
            if bucket.first().is_some_and(|(at, _)| *at <= now) {
                if let Some((at, key)) = bucket.pop_first() {
                    remove(at, &key);
                    processed += 1;
                }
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
