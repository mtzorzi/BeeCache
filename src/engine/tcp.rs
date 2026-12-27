//! Loopback TCP transport. The protocol handler runs on the owning worker.
use super::{Batch, BatchReply, Client, Command, Engine, Error, SetCondition, Shard};
use bytes::Bytes;
use std::time::Duration;
use std::{
    cell::RefCell,
    io,
    net::SocketAddr,
    rc::Rc,
    sync::{Arc, atomic::Ordering},
};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{Semaphore, oneshot},
    task::spawn_local,
};

/// Worker-local connection context. Await each operation before issuing the next.
pub struct Session {
    id: usize,
    shard: Rc<RefCell<Shard>>,
    client: Client,
}

impl Session {
    fn local(&self, key: &[u8]) -> Result<bool, Error> {
        if self.client.0.closed.load(Ordering::SeqCst) {
            return Err(Error::Closed);
        }
        Ok(self.client.0.owner(key) == self.id)
    }

    pub async fn set(&mut self, key: Bytes, value: Bytes) -> Result<(), Error> {
        self.set_with_options(key, value, SetCondition::Always, None)
            .await
            .map(|_| ())
    }

    pub async fn set_expiring(
        &mut self,
        key: Bytes,
        value: Bytes,
        ttl: Duration,
    ) -> Result<(), Error> {
        self.set_with_options(key, value, SetCondition::Always, Some(ttl))
            .await
            .map(|_| ())
    }

    /// Returns false on a condition miss. A successful write replaces any old TTL.
    pub async fn set_with_options(
        &mut self,
        key: Bytes,
        value: Bytes,
        condition: SetCondition,
        ttl: Option<Duration>,
    ) -> Result<bool, Error> {
        if self.local(&key)? {
            self.shard
                .borrow_mut()
                .set_with_options(&key, value, condition, ttl)
                .map_err(Error::from)
        } else {
            self.client
                .set_with_options(key, value, condition, ttl)
                .await
        }
    }

    pub async fn change_ttl(&mut self, key: Bytes, ttl: Option<Duration>) -> Result<bool, Error> {
        if self.local(&key)? {
            self.shard
                .borrow_mut()
                .change_ttl(&key, ttl)
                .map_err(Error::from)
        } else {
            self.client.change_ttl(key, ttl).await
        }
    }
    pub async fn ttl(&mut self, key: Bytes, millis: bool) -> Result<i64, Error> {
        if self.local(&key)? {
            Ok(self.shard.borrow().ttl(&key, millis))
        } else {
            self.client.ttl(key, millis).await
        }
    }
    pub async fn get(&mut self, key: Bytes) -> Result<Option<Bytes>, Error> {
        if self.local(&key)? {
            Ok(self.shard.borrow().get(&key).cloned())
        } else {
            self.client.get(key).await
        }
    }
    pub async fn del(&mut self, key: Bytes) -> Result<bool, Error> {
        if self.local(&key)? {
            Ok(self.shard.borrow_mut().delete(&key))
        } else {
            self.client.del(key).await
        }
    }
    pub async fn exists(&mut self, key: Bytes) -> Result<bool, Error> {
        if self.local(&key)? {
            Ok(self.shard.borrow().exists(&key))
        } else {
            self.client.exists(key).await
        }
    }
}

impl Session {
    pub async fn batch(&mut self, op: Batch, args: &[Bytes]) -> Result<BatchReply, Error> {
        let stride = if op == Batch::Set { 2 } else { 1 };
        if args.is_empty() || args.len() > 15 || !args.len().is_multiple_of(stride) {
            return Ok(BatchReply::InvalidArguments);
        }
        let owner = self.client.owner(&args[0]);
        if args
            .iter()
            .step_by(stride)
            .skip(1)
            .any(|key| self.client.owner(key) != owner)
        {
            return Ok(BatchReply::CrossSlot);
        }
        if self.local(&args[0])? {
            return Ok(op.execute(&mut self.shard.borrow_mut(), args)?);
        }
        let (tx, rx) = oneshot::channel();
        self.client
            .enqueue(owner, Command::Batch(op, args.to_vec(), tx))
            .await?;
        Ok(rx.await.map_err(|_| Error::WorkerUnavailable)??)
    }
}

/// The accept loop lives on worker zero until engine shutdown or an accept error.
/// Shutdown drops open sockets and unfinished handlers. Admitted storage work drains.
pub struct Listener {
    pub address: SocketAddr,
    done: oneshot::Receiver<io::Result<()>>,
}

impl Listener {
    /// Reports listener failures. Engine shutdown cancels the accept loop.
    pub async fn wait(self) -> io::Result<()> {
        self.done
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::Interrupted, "listener stopped"))?
    }
}

impl Engine {
    /// Bind a loopback address (port zero is supported). The limit is per listener.
    /// The handler must yield cooperatively and bound its own buffers.
    pub async fn listen<F, Fut>(
        &self,
        address: SocketAddr,
        limit: usize,
        handler: F,
    ) -> io::Result<Listener>
    where
        F: Fn(TcpStream, Session) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + 'static,
    {
        if !address.ip().is_loopback() || !(1..=Semaphore::MAX_PERMITS).contains(&limit) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected loopback and a valid connection limit",
            ));
        }
        let (ready, started) = oneshot::channel();
        let (finish, done) = oneshot::channel();
        let client = self.client();
        self.client
            .enqueue(
                0,
                Command::Launch(Box::new(move |_| {
                    spawn_local(async move {
                        let bind = || {
                            let socket = if address.is_ipv4() {
                                tokio::net::TcpSocket::new_v4()?
                            } else {
                                tokio::net::TcpSocket::new_v6()?
                            };
                            socket.bind(address)?;
                            socket.listen(limit.clamp(1, 1024) as u32)
                        };
                        let listener = match bind() {
                            Ok(l) => l,
                            Err(e) => {
                                let _ = ready.send(Err(e));
                                return;
                            }
                        };
                        let address = match listener.local_addr() {
                            Ok(a) => a,
                            Err(e) => {
                                let _ = ready.send(Err(e));
                                return;
                            }
                        };
                        if ready.send(Ok(address)).is_err() {
                            return;
                        }
                        let result = accept(listener, client, limit, Arc::new(handler)).await;
                        let _ = finish.send(result);
                    });
                })),
            )
            .await
            .map_err(io::Error::other)?;
        let address = started.await.map_err(io::Error::other)??;
        Ok(Listener { address, done })
    }
}

async fn accept<F, Fut>(
    listener: TcpListener,
    client: Client,
    limit: usize,
    handler: Arc<F>,
) -> io::Result<()>
where
    F: Fn(TcpStream, Session) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = ()> + 'static,
{
    let slots = Arc::new(Semaphore::new(limit));
    let mut id = 0;
    loop {
        let permit = slots
            .clone()
            .acquire_owned()
            .await
            .map_err(io::Error::other)?;
        let stream = match listener.accept().await {
            Ok((stream, _)) => stream.into_std()?,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::Interrupted | io::ErrorKind::ConnectionAborted
                ) =>
            {
                continue;
            }
            Err(e) => return Err(e),
        };
        // Re-register the nonblocking socket with its destination I/O driver.
        let handler = handler.clone();
        let route = client.clone();
        client
            .enqueue(
                id,
                Command::Launch(Box::new(move |shard| {
                    spawn_local(async move {
                        let _permit = permit;
                        if let Ok(socket) = TcpStream::from_std(stream) {
                            if socket.set_nodelay(true).is_err() {
                                return;
                            }
                            handler(
                                socket,
                                Session {
                                    id,
                                    shard,
                                    client: route,
                                },
                            )
                            .await;
                        }
                    });
                })),
            )
            .await
            .map_err(io::Error::other)?;
        id = (id + 1) % client.0.queues.len();
    }
}
