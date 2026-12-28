//! Fixed worker pool with one private shard per OS thread.
mod batch;
pub mod stats;
pub mod tcp;
pub use batch::{Batch, BatchReply};
use std::{
    cell::RefCell,
    hash::{BuildHasher, RandomState},
    io,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};

use bytes::Bytes;
use tokio::{
    runtime::Builder,
    sync::{Semaphore, mpsc, oneshot},
};

use crate::storage::{DEFAULT_STORAGE_BYTES, DEFAULT_TICK, Shard, WriteError};
pub use crate::storage::{EvictionPolicy, SetCondition};
use std::time::Duration;

#[derive(Debug)]
pub enum Error {
    InvalidWorkers,
    InvalidBudget,
    OutOfMemory,
    InvalidExpiration,
    InvalidCapacity,
    Startup(io::Error),
    Closed,
    WorkerUnavailable,
    JoinFailed,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidExpiration => f.write_str("invalid expiration or tick duration"),
            Self::InvalidBudget => f.write_str("storage budget below minimum shard cost"),
            Self::OutOfMemory => f.write_str("storage memory exhausted"),
            Self::InvalidWorkers => f.write_str("invalid worker count"),
            Self::InvalidCapacity => f.write_str("invalid queue capacity"),
            Self::Startup(e) => write!(f, "worker startup failed: {e}"),
            Self::Closed => f.write_str("engine closed"),
            Self::WorkerUnavailable => f.write_str("worker unavailable"),
            Self::JoinFailed => f.write_str("worker or join task failed"),
        }
    }
}
impl std::error::Error for Error {}

impl From<WriteError> for Error {
    fn from(e: WriteError) -> Self {
        match e {
            WriteError::InvalidExpiration => Self::InvalidExpiration,
            WriteError::OutOfMemory => Self::OutOfMemory,
        }
    }
}

enum Command {
    Batch(
        Batch,
        Vec<Bytes>,
        oneshot::Sender<Result<BatchReply, WriteError>>,
    ),
    Set(
        Bytes,
        Bytes,
        SetCondition,
        Option<Duration>,
        oneshot::Sender<Result<bool, WriteError>>,
    ),
    Get(Bytes, oneshot::Sender<Option<Bytes>>),
    Del(Bytes, oneshot::Sender<bool>),
    Exists(Bytes, oneshot::Sender<bool>),
    ChangeTtl(
        Bytes,
        Option<Duration>,
        oneshot::Sender<Result<bool, WriteError>>,
    ),
    Ttl(Bytes, bool, oneshot::Sender<i64>),
    Launch(Box<dyn FnOnce(Rc<RefCell<Shard>>) + Send>),
    Wake,
}

impl Command {
    fn execute(self, shard: &mut Shard) {
        // Losing the reply receiver never rolls back an accepted write.
        match self {
            Self::Set(k, v, condition, ttl, tx) => {
                let _ = tx.send(shard.set_with_options(&k, v, condition, ttl));
            }
            Self::Batch(op, args, tx) => {
                let _ = tx.send(op.execute(shard, &args));
            }
            Self::Get(k, tx) => {
                let _ = tx.send(shard.get(&k).cloned());
            }
            Self::Del(k, tx) => {
                let _ = tx.send(shard.delete(&k));
            }
            Self::Exists(k, tx) => {
                let _ = tx.send(shard.exists(&k));
            }
            Self::ChangeTtl(k, ttl, tx) => {
                let _ = tx.send(shard.change_ttl(&k, ttl));
            }
            Self::Ttl(k, ms, tx) => {
                let _ = tx.send(shard.ttl(&k, ms));
            }
            Self::Wake | Self::Launch(_) => unreachable!("control message in storage dispatch"),
        }
    }
}

// Keep capacity permits separate from MPSC reservations. A suspended
// producer must never hold the receiver open during shutdown.
struct Queue {
    stats: stats::Published,
    tx: mpsc::Sender<(Command, Option<tokio::sync::OwnedSemaphorePermit>)>,
    slots: Arc<Semaphore>,
}

type Inbox = mpsc::Receiver<(Command, Option<tokio::sync::OwnedSemaphorePermit>)>;

impl Queue {
    fn new(capacity: usize) -> (Self, Inbox) {
        // One extra slot guarantees delivery of the shutdown wakeup.
        let (tx, rx) = mpsc::channel(capacity + 1);
        (
            Self {
                tx,
                stats: Default::default(),
                slots: Arc::new(Semaphore::new(capacity)),
            },
            rx,
        )
    }
}

struct Router {
    hash: RandomState,
    queues: Vec<Queue>,
    closed: Arc<AtomicBool>,
}

impl Router {
    fn owner(&self, key: &[u8]) -> usize {
        (self.hash.hash_one(key) % self.queues.len() as u64) as usize
    }

    fn close(&self) {
        if !self.closed.swap(true, Ordering::SeqCst) {
            for queue in &self.queues {
                queue.slots.close();
                let _ = queue.tx.try_send((Command::Wake, None));
            }
        }
    }
}

/// Cloneable access to the engine. Full queues suspend producers.
/// Cancellation after enqueue discards only the reply.
#[derive(Clone)]
pub struct Client(Arc<Router>);

impl Client {
    /// Process-local routing only. Ownership can change on restart.
    pub fn owner(&self, key: &[u8]) -> usize {
        self.0.owner(key)
    }

    async fn request<T>(
        &self,
        key: Bytes,
        make: impl FnOnce(Bytes, oneshot::Sender<T>) -> Command,
    ) -> Result<T, Error> {
        let (tx, rx) = oneshot::channel();
        self.enqueue(self.0.owner(&key), make(key, tx)).await?;
        rx.await.map_err(|_| Error::WorkerUnavailable)
    }

    async fn enqueue(&self, id: usize, command: Command) -> Result<(), Error> {
        let router = &self.0;
        if router.closed.load(Ordering::SeqCst) {
            return Err(Error::Closed);
        }
        let queue = &router.queues[id];
        let permit = queue
            .slots
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| Error::Closed)?;
        if router.closed.load(Ordering::SeqCst) {
            return Err(Error::Closed);
        }
        queue.tx.try_send((command, Some(permit))).map_err(|_| {
            if router.closed.load(Ordering::SeqCst) {
                Error::Closed
            } else {
                Error::WorkerUnavailable
            }
        })?;
        Ok(())
    }

    /// Transfers the value unchanged. Detach small slices of large buffers first.
    pub async fn set(&self, key: Bytes, value: Bytes) -> Result<(), Error> {
        self.set_with_options(key, value, SetCondition::Always, None)
            .await
            .map(|_| ())
    }

    pub async fn set_expiring(&self, key: Bytes, value: Bytes, ttl: Duration) -> Result<(), Error> {
        self.set_with_options(key, value, SetCondition::Always, Some(ttl))
            .await
            .map(|_| ())
    }

    /// Returns false on a condition miss. A successful write replaces any old TTL.
    pub async fn set_with_options(
        &self,
        key: Bytes,
        value: Bytes,
        condition: SetCondition,
        ttl: Option<Duration>,
    ) -> Result<bool, Error> {
        self.request(key, |k, tx| Command::Set(k, value, condition, ttl, tx))
            .await?
            .map_err(Error::from)
    }

    /// None persists a key. Zero deletes it immediately.
    pub async fn change_ttl(&self, key: Bytes, ttl: Option<Duration>) -> Result<bool, Error> {
        self.request(key, |k, tx| Command::ChangeTtl(k, ttl, tx))
            .await?
            .map_err(Error::from)
    }
    /// Return seconds or milliseconds, -1 for persistent and -2 for absent.
    pub async fn ttl(&self, key: Bytes, millis: bool) -> Result<i64, Error> {
        self.request(key, |k, tx| Command::Ttl(k, millis, tx)).await
    }
    pub async fn get(&self, key: Bytes) -> Result<Option<Bytes>, Error> {
        self.request(key, Command::Get).await
    }
    pub async fn del(&self, key: Bytes) -> Result<bool, Error> {
        self.request(key, Command::Del).await
    }
    pub async fn exists(&self, key: Bytes) -> Result<bool, Error> {
        self.request(key, Command::Exists).await
    }
}

#[cfg(test)]
async fn serve(rx: Inbox, tick: Duration, budget: usize, policy: EvictionPolicy) {
    worker_loop(
        rx,
        tick,
        budget,
        policy,
        (Default::default(), Arc::new(Semaphore::new(1))),
    )
    .await;
}

async fn worker_loop(
    mut rx: Inbox,
    tick: Duration,
    budget: usize,
    policy: EvictionPolicy,
    published: (stats::Published, Arc<Semaphore>),
) {
    let shard = Rc::new(RefCell::new(
        Shard::configured(tick, budget, policy).expect("validated shard budget"),
    ));
    let local = shard.clone();
    let cleanup = tokio::task::spawn_local(async move {
        let mut timer = tokio::time::interval(tick);
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            timer.tick().await;
            local.borrow_mut().reclaim();
        }
    });
    let local = shard.clone();
    let reporter = tokio::task::spawn_local(async move {
        let mut timer = tokio::time::interval(Duration::from_secs(1));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            timer.tick().await;
            stats::publish(
                &published.0,
                &local.borrow(),
                published.1.available_permits(),
            );
        }
    });
    while let Some((command, slot)) = rx.recv().await {
        drop(slot);
        match command {
            Command::Wake => rx.close(),
            Command::Launch(start) => start(shard.clone()),
            op => op.execute(&mut shard.borrow_mut()),
        }
    }
    cleanup.abort();
    reporter.abort();
}

fn join_all(threads: Vec<JoinHandle<()>>) -> Result<(), Error> {
    let mut result = Ok(());
    for handle in threads {
        if handle.join().is_err() {
            result = Err(Error::JoinFailed);
        }
    }
    result
}

/// Lifecycle owner. Drop signals shutdown without waiting for thread exit.
pub struct Engine {
    client: Client,
    threads: Vec<JoinHandle<()>>,
}

impl Engine {
    /// Synchronous startup. Call before entering the application event loop.
    pub fn start(workers: usize, capacity: usize) -> Result<Self, Error> {
        Self::start_with_tick(workers, capacity, DEFAULT_TICK)
    }

    /// Active cleanup cadence. Logical expiration is independent of this interval.
    pub fn start_with_tick(workers: usize, capacity: usize, tick: Duration) -> Result<Self, Error> {
        Self::start_with_budget(workers, capacity, tick, DEFAULT_STORAGE_BYTES)
    }

    /// Divide a fixed total storage budget across owners in index order.
    pub fn start_with_budget(
        workers: usize,
        capacity: usize,
        tick: Duration,
        total: usize,
    ) -> Result<Self, Error> {
        Self::start_with_policy(workers, capacity, tick, total, EvictionPolicy::NoEviction)
    }

    /// Select one policy at startup. Each owner maintains a separate hand.
    pub fn start_with_policy(
        workers: usize,
        capacity: usize,
        tick: Duration,
        total: usize,
        policy: EvictionPolicy,
    ) -> Result<Self, Error> {
        if !(Duration::from_millis(1)..=Duration::from_secs(60)).contains(&tick) {
            return Err(Error::InvalidExpiration);
        }
        if workers == 0 || workers > isize::MAX as usize / size_of::<Queue>() {
            return Err(Error::InvalidWorkers);
        }
        if capacity == 0 || capacity >= Semaphore::MAX_PERMITS {
            return Err(Error::InvalidCapacity);
        }
        if Shard::with_policy(total / workers, policy).is_none() {
            return Err(Error::InvalidBudget);
        }
        let closed = Arc::new(AtomicBool::new(false));
        let mut queues = Vec::new();
        let mut threads = Vec::new();
        queues
            .try_reserve_exact(workers)
            .map_err(|_| Error::InvalidWorkers)?;
        threads
            .try_reserve_exact(workers)
            .map_err(|_| Error::InvalidWorkers)?;
        for id in 0..workers {
            let budget = total / workers + usize::from(id < total % workers);
            let (tx, rx) = Queue::new(capacity);

            let published = (tx.stats.clone(), tx.slots.clone());
            let (ready, started) = std::sync::mpsc::sync_channel(1);
            let worker = thread::Builder::new()
                .name(format!("beecache-{id}"))
                .spawn(move || {
                    match Builder::new_current_thread()
                        .enable_io()
                        .enable_time()
                        .build()
                    {
                        Ok(runtime) => {
                            if ready.send(Ok(())).is_ok() {
                                tokio::task::LocalSet::new().block_on(
                                    &runtime,
                                    worker_loop(rx, tick, budget, policy, published),
                                );
                            }
                        }
                        Err(err) => {
                            let _ = ready.send(Err(Error::Startup(err)));
                        }
                    }
                });
            let status = match worker {
                Ok(handle) => {
                    threads.push(handle);
                    started.recv().unwrap_or(Err(Error::WorkerUnavailable))
                }
                Err(err) => Err(Error::Startup(err)),
            };
            if let Err(err) = status {
                drop(tx);
                drop(queues);
                join_all(threads)?;
                return Err(err);
            }
            queues.push(tx);
        }
        let router = Router {
            hash: RandomState::new(),
            queues,
            closed,
        };
        Ok(Self {
            client: Client(Arc::new(router)),
            threads,
        })
    }

    pub fn client(&self) -> Client {
        self.client.clone()
    }

    /// Reject new and still-waiting requests, drain admitted commands and join
    /// every worker. Must be polled inside a Tokio runtime.
    pub async fn shutdown(mut self) -> Result<(), Error> {
        self.client.0.close();
        let threads = std::mem::take(&mut self.threads);
        tokio::task::spawn_blocking(move || join_all(threads))
            .await
            .map_err(|_| Error::JoinFailed)?
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.client.0.close();
    }
}

#[cfg(test)]
mod tests;
