//! Counters on a dedicated worker thread. Only publication uses a shared lock.
use super::{Client, Shard};
use std::{
    cell::RefCell,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub const COMMANDS: [&str; 14] = [
    "ping", "set", "get", "del", "exists", "expire", "persist", "ttl", "pttl", "mget", "mset",
    "auth", "other", "invalid",
];
pub const BUCKET_US: [u64; 6] = [10, 100, 1000, 10000, 100000, 1000000];

#[derive(Default, Clone, Copy)]
pub struct Traffic {
    pub calls: [u64; COMMANDS.len()],
    pub errors: u64,
    pub latency_ns: u64,
    pub buckets: [u64; BUCKET_US.len()],
    pub active: usize,
    pub accepted: u64,
    pub received: u64,
    pub sent: u64,
}

thread_local! {
    static LOCAL:RefCell<Traffic>=RefCell::default();
}

pub struct Connection(std::marker::PhantomData<std::rc::Rc<()>>);
impl Connection {
    pub fn open() -> Self {
        LOCAL.with_borrow_mut(|t| {
            t.active += 1;
            t.accepted += 1;
        });
        Self(std::marker::PhantomData)
    }
    pub fn bytes(&self, received: usize, sent: usize) {
        LOCAL.with_borrow_mut(|t| {
            t.received += received as u64;
            t.sent += sent as u64;
        });
    }
    pub fn record(&self, name: Option<&[u8]>, error: bool, elapsed: Duration) {
        let idx = name.map_or(COMMANDS.len() - 1, |n| {
            COMMANDS[..COMMANDS.len() - 2]
                .iter()
                .position(|c| n.eq_ignore_ascii_case(c.as_bytes()))
                .unwrap_or(COMMANDS.len() - 2)
        });
        LOCAL.with_borrow_mut(|t| {
            t.calls[idx] += 1;
            t.errors += u64::from(error);
            t.latency_ns = t.latency_ns.saturating_add(elapsed.as_nanos() as u64);
            if let Some(i) = BUCKET_US
                .iter()
                .position(|us| elapsed <= Duration::from_micros(*us))
            {
                t.buckets[i] += 1;
            }
        });
    }
}
impl Drop for Connection {
    fn drop(&mut self) {
        LOCAL.with_borrow_mut(|t| t.active -= 1);
    }
}

#[derive(Clone, Copy)]
pub struct Snapshot {
    pub at: Instant,
    pub traffic: Traffic,
    pub storage: crate::storage::Counters,
    pub bytes: usize,
    pub payload: usize,
    pub objects: usize,
    pub budget: usize,
    pub free_slots: usize,
}
pub(super) type Published = Arc<Mutex<Option<Snapshot>>>;

pub(super) fn publish(dest: &Published, shard: &Shard, free_slots: usize) {
    let mem = shard.memory_usage();
    let snap = Snapshot {
        at: Instant::now(),
        traffic: LOCAL.with_borrow(|t| *t),
        storage: shard.counters.get(),
        bytes: mem.accounted_bytes,
        payload: mem.payload_bytes,
        objects: mem.entries,
        budget: shard.budget_bytes(),
        free_slots,
    };
    *dest.lock().unwrap_or_else(|e| e.into_inner()) = Some(snap);
}

impl Client {
    /// One optional sample per owner in worker order. Never enqueue scrape work.
    pub fn snapshots(&self) -> Vec<Option<Snapshot>> {
        self.0
            .queues
            .iter()
            .map(|q| *q.stats.lock().unwrap_or_else(|e| e.into_inner()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_command_labels_and_connection_lifetime() {
        std::thread::spawn(|| {
            let conn = Connection::open();
            conn.record(Some(b"gEt"), false, Duration::from_micros(10));
            conn.record(Some(b"arbitrary"), true, Duration::from_secs(3));
            conn.record(None, true, Duration::ZERO);
            conn.bytes(23, 5);
            LOCAL.with_borrow(|t| {
                assert_eq!((t.active, t.accepted, t.received, t.sent), (1, 1, 23, 5));
                assert_eq!((t.calls[2], t.calls[12], t.calls[13]), (1, 1, 1));
                assert_eq!(t.errors, 2);
                assert_eq!(t.buckets, [2, 0, 0, 0, 0, 0]);
            });
            drop(conn);
            LOCAL.with_borrow(|t| assert_eq!(t.active, 0));
        })
        .join()
        .unwrap();
    }
}
