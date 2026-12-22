use super::*;
use std::{
    task::{Context, Waker},
    time::Duration,
};
use tokio::{task::JoinSet, time::timeout};

fn run(test: impl Future<Output = ()>) {
    Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(async {
            timeout(Duration::from_secs(5), test)
                .await
                .expect("possible deadlock");
        });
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
        let worker = tokio::spawn(serve(rx));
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
