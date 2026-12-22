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
            assert_eq!(first.as_ptr(), value.as_ptr());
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
        let worker = tokio::task::spawn_local(serve(rx));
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
        serve(rx).await;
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
