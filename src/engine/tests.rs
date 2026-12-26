use super::*;
use std::{
    task::{Context, Waker},
    time::Duration,
};
use tokio::{task::JoinSet, time::timeout};

fn run(test: impl Future<Output = ()>) {
    Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .unwrap()
        .block_on(tokio::task::LocalSet::new().run_until(async {
            timeout(Duration::from_secs(5), test)
                .await
                .expect("possible deadlock");
        }));
}

#[test]
fn invalid_configuration() {
    for n in [0, usize::MAX] {
        assert!(matches!(Engine::start(n, 1), Err(Error::InvalidWorkers)));
        assert!(matches!(Engine::start(1, n), Err(Error::InvalidCapacity)));
    }
}

#[test]
fn binary_roundtrip_and_shutdown() {
    run(async {
        for n in [1, 4] {
            let engine = Engine::start(n, 2).unwrap();
            let c = engine.client();
            let key = Bytes::from_static(b"\0\xff");
            let value = Bytes::from(vec![0, 255, 42]);
            assert_eq!(c.get(key.clone()).await.unwrap(), None);
            c.set(key.clone(), value.clone()).await.unwrap();
            let first = c.get(key.clone()).await.unwrap().unwrap();
            // SET isolates storage from caller buffers. GET still shares the stored bytes.
            assert_ne!(first.as_ptr(), value.as_ptr());
            let second = c.get(key.clone()).await.unwrap().unwrap();
            assert_eq!(first.as_ptr(), second.as_ptr());
            c.set(key.clone(), Bytes::new()).await.unwrap();
            assert!(c.exists(key.clone()).await.unwrap());
            assert_eq!(c.get(key.clone()).await.unwrap(), Some(Bytes::new()));
            assert!(c.del(key.clone()).await.unwrap());
            assert!(!c.del(key.clone()).await.unwrap());
            assert_eq!(first, value);
            engine.shutdown().await.unwrap();
            assert!(matches!(c.get(key).await, Err(Error::Closed)));
            assert!(c.0.queues.iter().all(|q| q.tx.is_closed()));
        }
    });
}

#[test]
fn only_the_routed_worker_stores_the_key() {
    run(async {
        let engine = Engine::start(3, 1).unwrap();
        let c = engine.client();
        let key = Bytes::from_static(b"\xff\0a");
        let owner = c.0.owner(&key);
        c.set(key.clone(), Bytes::new()).await.unwrap();
        assert_eq!(engine.client().0.owner(&[255, 0, 97]), owner);
        for (id, q) in c.0.queues.iter().enumerate() {
            let (tx, rx) = oneshot::channel();
            q.tx.send((Command::Exists(key.clone(), tx), None))
                .await
                .unwrap();
            assert_eq!(rx.await.unwrap(), id == owner);
        }
        engine.shutdown().await.unwrap();
    });
}

#[test]
fn concurrent_clients() {
    run(async {
        let engine = Engine::start(4, 1).unwrap();
        let mut jobs = JoinSet::new();
        for i in 0..128u8 {
            let c = engine.client();
            jobs.spawn(async move {
                let k = Bytes::from(vec![i]);
                c.set(k.clone(), k.clone()).await.unwrap();
                assert_eq!(c.get(k.clone()).await.unwrap(), Some(k));
            });
        }
        while let Some(job) = jobs.join_next().await {
            job.unwrap();
        }
        engine.shutdown().await.unwrap();
    });
}

// Keep the receiver under test control to force specific queue states.
fn paused() -> (Client, Inbox) {
    let (tx, rx) = Queue::new(1);
    (
        Client(Arc::new(Router {
            hash: RandomState::new(),
            queues: vec![tx],
            closed: Arc::new(AtomicBool::new(false)),
        })),
        rx,
    )
}

#[test]
fn full_queue_suspends_then_resumes() {
    run(async {
        let (c, mut rx) = paused();
        let mut first = std::pin::pin!(c.exists(Bytes::new()));
        assert!(
            first
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        let mut read = std::pin::pin!(c.get(Bytes::new()));
        assert!(
            read.as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        assert_eq!(rx.len(), 1);
        let (cmd, slot) = rx.recv().await.unwrap();
        drop(slot);
        cmd.execute(&mut Shard::new());
        assert!(!first.await.unwrap());
        let worker = tokio::task::spawn_local(serve(
            rx,
            DEFAULT_TICK,
            DEFAULT_STORAGE_BYTES,
            EvictionPolicy::NoEviction,
        ));
        assert_eq!(read.await.unwrap(), None);
        c.0.close();
        worker.await.unwrap();
    });
}

#[test]
fn shutdown_drains_accepted_commands_and_rejects_waiters() {
    run(async {
        let (c, rx) = paused();
        let mut write = std::pin::pin!(c.set(Bytes::new(), Bytes::new()));
        let mut waiting = std::pin::pin!(c.exists(Bytes::new()));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(write.as_mut().poll(&mut cx).is_pending());
        assert_eq!(rx.len(), 1);
        assert!(waiting.as_mut().poll(&mut cx).is_pending());
        c.0.close();
        serve(
            rx,
            DEFAULT_TICK,
            DEFAULT_STORAGE_BYTES,
            EvictionPolicy::NoEviction,
        )
        .await;
        write.await.unwrap();
        assert!(matches!(waiting.await, Err(Error::Closed)));
    });
}

#[test]
fn disconnected_worker_is_reported() {
    run(async {
        let (c, rx) = paused();
        drop(rx);
        assert!(matches!(
            c.del(Bytes::new()).await,
            Err(Error::WorkerUnavailable)
        ));
    });
}

use std::net::SocketAddr;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};

fn loopback() -> SocketAddr {
    ([127, 0, 0, 1], 0).into()
}

#[test]
fn tcp_loopback_only_and_bind_errors() {
    run(async {
        let engine = Engine::start(1, 1).unwrap();
        let noop = |_, _| async {};
        for (addr, limit) in [(loopback(), 0), (([0, 0, 0, 0], 0).into(), 1)] {
            assert!(
                matches!(engine.listen(addr,limit,noop).await,Err(e) if e.kind()==io::ErrorKind::InvalidInput)
            );
        }
        let listener = engine.listen(loopback(), 1, noop).await.unwrap();
        assert!(
            matches!(engine.listen(listener.address,1,noop).await,Err(e) if e.kind()==io::ErrorKind::AddrInUse)
        );
        engine.shutdown().await.unwrap();
    });
}

async fn check_conditional_set(session: &mut tcp::Session, key: &Bytes) {
    assert!(
        !session
            .set_with_options(key.clone(), Bytes::new(), SetCondition::IfAbsent, None)
            .await
            .unwrap()
    );
    let stored = session.get(key.clone()).await.unwrap().unwrap();
    assert!(
        session
            .set_with_options(
                key.clone(),
                stored,
                SetCondition::IfPresent,
                Some(Duration::from_secs(60))
            )
            .await
            .unwrap()
    );
}

#[test]
fn tcp_local_path_bypasses_saturated_queue() {
    run(async {
        let engine = Engine::start(1, 1).unwrap();
        let listener = engine
            .listen(loopback(), 1, |mut socket, mut session| async move {
                socket.write_u8(1).await.unwrap();
                let value = socket.read_u8().await.unwrap();
                let key = Bytes::new();
                session
                    .set(key.clone(), Bytes::from(vec![value]))
                    .await
                    .unwrap();
                check_conditional_set(&mut session, &key).await;
                assert!((1..=60000).contains(&session.ttl(key.clone(), true).await.unwrap()));
                assert!(session.change_ttl(key.clone(), None).await.unwrap());
                assert_eq!(session.ttl(key.clone(), false).await.unwrap(), -1);
                assert!(session.exists(key.clone()).await.unwrap());
                let result = session.get(key.clone()).await.unwrap().unwrap();
                assert!(session.del(key).await.unwrap());
                socket.write_all(&result).await.unwrap();
            })
            .await
            .unwrap();
        let mut socket = TcpStream::connect(listener.address).await.unwrap();
        assert_eq!(socket.read_u8().await.unwrap(), 1);
        let slot = engine.client.0.queues[0].slots.acquire().await.unwrap();
        socket.write_u8(255).await.unwrap();
        assert_eq!(socket.read_u8().await.unwrap(), 255);
        drop(slot);
        engine.shutdown().await.unwrap();
    });
}

#[test]
fn tcp_round_robin_remote_operations_and_idle_shutdown() {
    run(async {
        let engine = Engine::start(2, 1).unwrap();
        let key = Bytes::from_static(b"\xff\0");
        let owner = engine.client.0.owner(&key);
        let listener = engine
            .listen(loopback(), 2, move |mut socket, mut session| {
                let key = key.clone();
                async move {
                    let thread = thread::current();
                    let id = thread
                        .name()
                        .unwrap()
                        .strip_prefix("beecache-")
                        .unwrap()
                        .parse::<u8>()
                        .unwrap();
                    socket.write_u8(id).await.unwrap();
                    let mut input = [0; 2];
                    if socket.read_exact(&mut input).await.is_err() {
                        return;
                    }
                    session
                        .set(key.clone(), Bytes::copy_from_slice(&input))
                        .await
                        .unwrap();
                    check_conditional_set(&mut session, &key).await;
                    assert!((1..=60000).contains(&session.ttl(key.clone(), true).await.unwrap()));
                    assert!(session.change_ttl(key.clone(), None).await.unwrap());
                    assert_eq!(session.ttl(key.clone(), false).await.unwrap(), -1);
                    assert!(session.exists(key.clone()).await.unwrap());
                    let result = session.get(key.clone()).await.unwrap().unwrap();
                    assert!(session.del(key).await.unwrap());
                    socket.write_all(&result).await.unwrap();
                }
            })
            .await
            .unwrap();
        let mut sockets = Vec::new();
        for id in 0..2 {
            let mut socket = TcpStream::connect(listener.address).await.unwrap();
            assert_eq!(socket.read_u8().await.unwrap(), id);
            sockets.push(socket);
        }
        let remote = &mut sockets[1 - owner];
        remote.write_u8(0).await.unwrap();
        remote.write_u8(255).await.unwrap();
        assert_eq!(remote.read_u16().await.unwrap(), 255);
        engine.shutdown().await.unwrap();
        assert_eq!(sockets[owner].read(&mut [0]).await.unwrap(), 0);
        assert_eq!(
            listener.wait().await.unwrap_err().kind(),
            io::ErrorKind::Interrupted
        );
    });
}

#[test]
fn tcp_connection_limit_releases_on_eof() {
    run(async {
        let engine = Engine::start(1, 2).unwrap();
        let listener = engine
            .listen(loopback(), 1, |mut socket, _| async move {
                socket.write_u8(7).await.unwrap();
                let _ = socket.read_u8().await;
            })
            .await
            .unwrap();
        let mut first = TcpStream::connect(listener.address).await.unwrap();
        assert_eq!(first.read_u8().await.unwrap(), 7);
        let mut next = TcpStream::connect(listener.address).await.unwrap();
        assert!(matches!(next.try_read(&mut [0]),Err(e) if e.kind()==io::ErrorKind::WouldBlock));
        drop(first);
        assert_eq!(next.read_u8().await.unwrap(), 7);
        engine.shutdown().await.unwrap();
    });
}

#[test]
fn invalid_tick_or_deadline_cannot_replace_value() {
    run(async {
        for tick in [Duration::ZERO, Duration::MAX] {
            assert!(matches!(
                Engine::start_with_tick(1, 1, tick),
                Err(Error::InvalidExpiration)
            ));
        }
        let engine = Engine::start(1, 1).unwrap();
        let client = engine.client();
        client
            .set(Bytes::new(), Bytes::from_static(b"ok"))
            .await
            .unwrap();
        for ttl in [Duration::ZERO, Duration::MAX] {
            assert!(matches!(
                client.set_expiring(Bytes::new(), Bytes::new(), ttl).await,
                Err(Error::InvalidExpiration)
            ));
        }
        assert_eq!(client.get(Bytes::new()).await.unwrap().unwrap(), b"ok"[..]);
        engine.shutdown().await.unwrap();
    });
}

#[test]
fn idle_worker_reclaims_without_reads() {
    run(async {
        tokio::time::pause();
        let (c, rx) = paused();
        let worker = tokio::task::spawn_local(serve(
            rx,
            Duration::from_millis(5),
            DEFAULT_STORAGE_BYTES,
            EvictionPolicy::NoEviction,
        ));
        c.set_expiring(Bytes::new(), Bytes::new(), Duration::from_millis(20))
            .await
            .unwrap();
        for (delay, count) in [(10, 1), (20, 0)] {
            tokio::time::sleep(Duration::from_millis(delay)).await;
            let (tx, rx) = oneshot::channel();
            c.enqueue(
                0,
                Command::Launch(Box::new(move |s| {
                    let _ = tx.send(s.borrow().len());
                })),
            )
            .await
            .unwrap();
            assert_eq!(rx.await.unwrap(), count);
        }
        c.0.close();
        worker.await.unwrap();
    });
}

/// Local cadence experiment. No timing threshold belongs in the quality gate.
#[test]
#[ignore = "manual wall-clock cleanup measurement"]
fn measure_reclamation_lag() {
    Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(tokio::task::LocalSet::new().run_until(async {
            for ms in [5, 10, 20] {
                let (c, rx) = paused();
                let tick = Duration::from_millis(ms);
                let worker = tokio::task::spawn_local(serve(
                    rx,
                    tick,
                    DEFAULT_STORAGE_BYTES,
                    EvictionPolicy::NoEviction,
                ));
                let (tx, ready) = oneshot::channel();
                c.enqueue(
                    0,
                    Command::Launch(Box::new(move |s| {
                        tokio::task::spawn_local(async move {
                            let mut samples = Vec::new();
                            for ttl in 1..=40 {
                                let ttl = Duration::from_millis(ttl);
                                let due = std::time::Instant::now() + ttl;
                                s.borrow_mut()
                                    .set_with_options(
                                        b"k",
                                        Bytes::new(),
                                        SetCondition::Always,
                                        Some(ttl),
                                    )
                                    .unwrap();
                                tokio::time::sleep(ttl).await;
                                while !s.borrow().is_empty() {
                                    tokio::time::sleep(Duration::from_millis(1)).await;
                                }
                                samples.push(due.elapsed().as_micros());
                            }
                            samples.sort_unstable();
                            let _ = tx.send(samples);
                        });
                    })),
                )
                .await
                .unwrap();
                let samples = timeout(Duration::from_secs(10), ready)
                    .await
                    .unwrap()
                    .unwrap();
                println!(
                    "tick={ms}ms, n=40, observed lag (us) p50={} p95={} max={}",
                    samples[19], samples[37], samples[39]
                );
                c.0.close();
                worker.await.unwrap();
            }
        }));
}

#[test]
fn exactly_one_concurrent_nx_wins() {
    run(async {
        for workers in [1, 4] {
            let engine = Engine::start(workers, 1).unwrap();
            let barrier = Arc::new(tokio::sync::Barrier::new(32));
            let mut jobs = JoinSet::new();
            for id in 0..32u8 {
                let client = engine.client();
                let barrier = barrier.clone();
                jobs.spawn(async move {
                    let value = Bytes::from(vec![id]);
                    barrier.wait().await;
                    client
                        .set_with_options(Bytes::new(), value.clone(), SetCondition::IfAbsent, None)
                        .await
                        .unwrap()
                        .then_some(value)
                });
            }
            let mut winners = Vec::new();
            while let Some(result) = jobs.join_next().await {
                if let Some(value) = result.unwrap() {
                    winners.push(value);
                }
            }
            assert_eq!(winners.len(), 1);
            assert_eq!(
                engine.client().get(Bytes::new()).await.unwrap(),
                winners.pop()
            );
            engine.shutdown().await.unwrap();
        }
    });
}

#[test]
fn budget_validates_minimum_per_owner() {
    let min = Shard::new().memory_usage().accounted_bytes;
    for total in [0, 2 * min - 1] {
        assert!(matches!(
            Engine::start_with_budget(2, 1, DEFAULT_TICK, total),
            Err(Error::InvalidBudget)
        ));
    }
}

#[test]
fn budget_isolated_concurrent_owners_and_remainder() {
    run(async {
        let mut probe = Shard::new();
        probe.set(&[0; 4], b"a").unwrap();
        let per = probe.memory_usage().accounted_bytes;
        let engine = Engine::start_with_budget(2, 2, DEFAULT_TICK, 2 * per + 1).unwrap();
        let c = engine.client();
        let keys = |owner| {
            (0..)
                .map(|i: u32| Bytes::copy_from_slice(&i.to_le_bytes()))
                .filter(|k| c.0.owner(k) == owner)
                .take(8)
                .collect::<Vec<_>>()
        };
        let a = keys(0);
        let b = keys(1);
        assert!(matches!(
            c.set(b[0].clone(), Bytes::from_static(b"ab")).await,
            Err(Error::OutOfMemory)
        ));
        let mut jobs = JoinSet::new();
        for key in b {
            let client = c.clone();
            jobs.spawn(async move { client.set(key, Bytes::from_static(b"a")).await });
        }
        let mut accepted = 0;
        while let Some(job) = jobs.join_next().await {
            match job.unwrap() {
                Ok(()) => accepted += 1,
                Err(Error::OutOfMemory) => (),
                other => panic!("unexpected result {other:?}"),
            }
        }
        assert_eq!(accepted, 1);
        c.set(a[0].clone(), Bytes::from_static(b"ab"))
            .await
            .unwrap();
        assert!(matches!(
            c.change_ttl(a[0].clone(), Some(DEFAULT_TICK)).await,
            Err(Error::OutOfMemory)
        ));
        assert_eq!(c.ttl(a[0].clone(), true).await.unwrap(), -1);
        engine.shutdown().await.unwrap();
    });
}

#[test]
fn sieve_eviction_stays_on_owning_worker() {
    check_owner(EvictionPolicy::Sieve(Default::default()));
}

#[test]
fn lru_eviction_stays_on_owning_worker() {
    check_owner(EvictionPolicy::Lru);
}

fn check_owner(policy: EvictionPolicy) {
    run(async {
        let mut probe = Shard::with_policy(DEFAULT_STORAGE_BYTES, policy).unwrap();
        probe.set(&[0; 4], b"x").unwrap();
        let per = probe.memory_usage().accounted_bytes;
        let engine = Engine::start_with_policy(2, 2, DEFAULT_TICK, per * 2, policy).unwrap();
        let client = engine.client();
        let keys = |owner| {
            let router = &client.0;
            (0..)
                .map(|i: u32| Bytes::copy_from_slice(&i.to_le_bytes()))
                .filter(move |k| router.owner(k) == owner)
        };
        let mut left = keys(0);
        let old = left.next().unwrap();
        let new = left.next().unwrap();
        let right = keys(1).next().unwrap();
        for key in [&old, &right, &new] {
            client
                .set(key.clone(), Bytes::from_static(b"x"))
                .await
                .unwrap();
        }
        assert!(client.get(old).await.unwrap().is_none());
        assert!(client.exists(right).await.unwrap());
        assert!(client.exists(new).await.unwrap());
        engine.shutdown().await.unwrap();
    });
}

#[test]
fn multi_accepted_write_survives_dropped_reply() {
    run(async {
        let engine = Engine::start(1, 1).unwrap();
        let client = engine.client();
        let (tx, rx) = oneshot::channel();
        drop(rx);
        let a = Bytes::from_static(b"a");
        let b = Bytes::from_static(b"b");
        client
            .enqueue(
                0,
                Command::Batch(
                    Batch::Set,
                    vec![a.clone(), b.clone(), b.clone(), a.clone()],
                    tx,
                ),
            )
            .await
            .unwrap();
        assert_eq!(client.get(a.clone()).await.unwrap(), Some(b.clone()));
        assert_eq!(client.get(b).await.unwrap(), Some(a));
        engine.shutdown().await.unwrap();
    });
}
