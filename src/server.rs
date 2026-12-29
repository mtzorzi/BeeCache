//! Sequential RESP2 dispatch keeps effects and replies in connection order.
use crate::security::{Access, Security};
use beecache::{
    engine::{Batch, BatchReply, Error, SetCondition, stats::Connection, tcp::Session},
    resp2::{Decoder, Reply},
};
use bytes::{Bytes, BytesMut};
use std::{
    future::poll_fn,
    pin::pin,
    task::Poll,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpStream,
};

const MAX_FRAME: usize = 1024 * 1024;
const MAX_ARGS: usize = 16;

#[cfg(test)]
pub async fn handle(socket: TcpStream, session: Session) {
    handle_sized(
        socket,
        session,
        MAX_BATCH_BYTES,
        MAX_BATCH_BYTES,
        Security::default(),
    )
    .await
}

pub async fn handle_sized(
    socket: TcpStream,
    session: Session,
    max_read: usize,
    reply_limit: usize,
    security: Security,
) {
    let traffic = Connection::open();
    let access = Access::new(security.password);
    if let Some(acceptor) = security.tls {
        if let Ok(Ok(mut tls)) =
            tokio::time::timeout(Duration::from_secs(5), acceptor.accept(socket)).await
        {
            serve(
                &mut tls,
                session,
                max_read,
                reply_limit,
                crate::resources::under_pressure,
                access,
                traffic,
            )
            .await;
            let _ = tokio::time::timeout(Duration::from_secs(1), tls.shutdown()).await;
        }
    } else {
        serve(
            socket,
            session,
            max_read,
            reply_limit,
            crate::resources::under_pressure,
            access,
            traffic,
        )
        .await;
    }
}

async fn send(socket: &mut (impl AsyncWrite + Unpin), data: &[u8]) -> std::io::Result<()> {
    socket.write_all(data).await?;
    socket.flush().await
}

const MAX_REPLIES: usize = 32;
const MAX_BATCH_BYTES: usize = 8192;
const MAX_BATCH_TIME: Duration = Duration::from_micros(100);

#[derive(Default)]
struct ReplyBatch {
    bytes: Vec<u8>,
    count: usize,
    started: Option<Instant>,
}

impl ReplyBatch {
    fn full(&self, now: Instant) -> bool {
        self.count >= MAX_REPLIES
            || self.bytes.len() >= MAX_BATCH_BYTES
            || self
                .started
                .is_some_and(|start| now.duration_since(start) >= MAX_BATCH_TIME)
    }

    fn fits(&self, reply: &[u8]) -> bool {
        reply.len() <= MAX_BATCH_BYTES - self.bytes.len()
    }

    fn append(&mut self, reply: &[u8], start: Instant) {
        let size = self.bytes.len() + reply.len();
        debug_assert!(size <= MAX_BATCH_BYTES);
        if self.bytes.capacity() < size {
            self.bytes
                .reserve_exact(size.next_power_of_two() - self.bytes.len());
        }
        self.bytes.extend_from_slice(reply);
        self.count += 1;
        self.started.get_or_insert(start);
    }

    // Do not hold earlier replies behind a saturated queue or a remote
    // owner. Resume the same future after flushing so a write runs once.
    async fn complete<T>(
        &mut self,
        command: impl Future<Output = T>,
        socket: &mut (impl AsyncWrite + Unpin),
        traffic: &Connection,
    ) -> std::io::Result<(T, Duration)> {
        let mut command = pin!(command);
        if self.bytes.is_empty() {
            return Ok((command.await, Duration::ZERO));
        }
        match poll_fn(|cx| Poll::Ready(command.as_mut().poll(cx))).await {
            Poll::Ready(result) => Ok((result, Duration::ZERO)),
            Poll::Pending => {
                let before = Instant::now();
                self.flush(socket, traffic).await?;
                let writing = before.elapsed();
                Ok((command.await, writing))
            }
        }
    }

    async fn flush(
        &mut self,
        socket: &mut (impl AsyncWrite + Unpin),
        traffic: &Connection,
    ) -> std::io::Result<()> {
        if !self.bytes.is_empty() {
            send(socket, &self.bytes).await?;
            traffic.bytes(0, self.bytes.len());
            self.bytes.clear();
            self.count = 0;
            self.started = None;
        }
        Ok(())
    }
}

async fn serve(
    mut socket: impl AsyncRead + AsyncWrite + Unpin,
    mut session: Session,
    max_read: usize,
    reply_limit: usize,
    mut pressure: impl FnMut() -> bool,
    mut access: Access,
    traffic: Connection,
) {
    let mut deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let mut decoder = Decoder::new(MAX_FRAME, MAX_ARGS);
    let mut buf = vec![0; 1024];
    let mut out = BytesMut::new();
    let mut replies = ReplyBatch::default();
    loop {
        let read = socket.read(&mut buf);
        let result = if access.locked {
            if tokio::time::Instant::now() >= deadline {
                return;
            }
            let Ok(result) = tokio::time::timeout_at(deadline, read).await else {
                return;
            };
            result
        } else {
            read.await
        };
        let n = match result {
            Ok(0) => {
                if decoder.finish().is_err() {
                    traffic.record(None, true, Duration::ZERO);
                    let message = b"-ERR truncated request\r\n";
                    if send(&mut socket, message).await.is_ok() {
                        traffic.bytes(0, message.len());
                    }
                }
                return;
            }
            Ok(n) => n,
            Err(_) => return,
        };
        traffic.bytes(n, 0);
        let grow = n == buf.len() && n < max_read;
        let mut input = &buf[..n];
        while !input.is_empty() {
            let args = match decoder.decode(&mut input) {
                Ok(Some(args)) => args,
                Ok(None) => break,
                Err(_) => {
                    traffic.record(None, true, Duration::ZERO);
                    if replies.flush(&mut socket, &traffic).await.is_err() {
                        return;
                    }
                    let message = b"-ERR protocol error\r\n";
                    if send(&mut socket, message).await.is_ok() {
                        traffic.bytes(0, message.len());
                    }
                    return;
                }
            };
            let start = Instant::now();
            let was_locked = access.locked;
            let auth = access.check(&args);
            let (result, writing) = if let Some(ref reply) = auth {
                reply.encode(&mut out).expect("static AUTH reply");
                (Ok(()), Duration::ZERO)
            } else {
                let command = execute(&mut session, &args, &mut out, pressure());
                let Ok(completed) = replies.complete(command, &mut socket, &traffic).await else {
                    return;
                };
                completed
            };
            let finished = Instant::now();
            traffic.record(
                args.first().map(|s| s.as_ref()),
                result.is_err() || out.first() == Some(&b'-'),
                finished.duration_since(start).saturating_sub(writing),
            );
            let mut terminal = false;
            if let Err(err) = result {
                out.extend_from_slice(match err {
                    Error::InvalidExpiration => b"-ERR invalid expire time\r\n",
                    Error::OutOfMemory => {
                        b"-OOM command not allowed when used memory > 'maxmemory'.\r\n"
                    }
                    _ => {
                        terminal = true;
                        b"-ERR engine unavailable\r\n"
                    }
                });
            }
            // AUTH replies keep their own write deadline. Large replies are
            // sent alone, without copying or splitting them at the batch cap.
            let single = auth.is_some() || terminal || out.len() >= MAX_BATCH_BYTES;
            if (single || !replies.fits(&out))
                && replies.flush(&mut socket, &traffic).await.is_err()
            {
                return;
            }
            if single || (input.is_empty() && replies.bytes.is_empty()) {
                if !was_locked && access.locked {
                    deadline = tokio::time::Instant::now() + Duration::from_secs(10);
                }
                let write = send(&mut socket, &out);
                let sent = if access.locked {
                    let Ok(result) = tokio::time::timeout_at(deadline, write).await else {
                        return;
                    };
                    result
                } else {
                    write.await
                };
                if sent.is_err() {
                    return;
                }
                traffic.bytes(0, out.len());
                if terminal {
                    return;
                }
            } else {
                replies.append(&out, start);
                if replies.full(finished) {
                    if replies.flush(&mut socket, &traffic).await.is_err() {
                        return;
                    }
                    if !input.is_empty() {
                        tokio::task::yield_now().await;
                    }
                }
            }
            // Retention is independent of the current read window.
            recycle_reply(&mut out, reply_limit);
        }
        // Includes partial next frames. Never wait for bytes to fill a batch.
        if replies.flush(&mut socket, &traffic).await.is_err() {
            return;
        }
        if grow {
            buf.resize(n * 2, 0);
        }
    }
}

// Accept canonical signed decimal integers without interpreting key or value bytes.
fn integer(raw: &[u8]) -> Option<i64> {
    let n = std::str::from_utf8(raw).ok()?.parse::<i64>().ok()?;
    (n.to_string().as_bytes() == raw).then_some(n)
}

fn duration(raw: &[u8], seconds: bool) -> Option<Duration> {
    let n = integer(raw)?;
    let ms = if seconds { n.checked_mul(1000)? } else { n };
    Some(Duration::from_millis(ms.max(0) as u64))
}

fn set_options(options: &[Bytes]) -> Result<(SetCondition, Option<Duration>), &'static str> {
    const SYNTAX: &str = "ERR syntax error";
    let mut condition = SetCondition::Always;
    let mut ttl = None;
    let mut args = options.iter();
    while let Some(arg) = args.next() {
        if arg.eq_ignore_ascii_case(b"NX") && condition == SetCondition::Always {
            condition = SetCondition::IfAbsent;
        } else if arg.eq_ignore_ascii_case(b"XX") && condition == SetCondition::Always {
            condition = SetCondition::IfPresent;
        } else if ttl.is_none()
            && (arg.eq_ignore_ascii_case(b"EX") || arg.eq_ignore_ascii_case(b"PX"))
        {
            let raw = args.next().ok_or(SYNTAX)?;
            let duration = duration(raw, arg.eq_ignore_ascii_case(b"EX"))
                .ok_or("ERR value is not an integer or out of range")?;
            if duration.is_zero() {
                return Err("ERR invalid expire time in 'set' command");
            }
            ttl = Some(duration);
        } else {
            return Err(SYNTAX);
        }
    }
    Ok((condition, ttl))
}

fn batch_command(name: &[u8]) -> Option<Batch> {
    [
        (b"MGET".as_slice(), Batch::Get),
        (b"MSET", Batch::Set),
        (b"DEL", Batch::Delete),
        (b"EXISTS", Batch::Exists),
    ]
    .into_iter()
    .find(|(cmd, _)| name.eq_ignore_ascii_case(cmd))
    .map(|(_, op)| op)
}

async fn execute(
    session: &mut Session,
    args: &[Bytes],
    out: &mut BytesMut,
    pressure: bool,
) -> Result<(), Error> {
    let Some((name, params)) = args.split_first() else {
        return Ok(());
    };
    let arity = Reply::Error("ERR wrong number of arguments");
    let value;
    let values;
    let reply = if name.eq_ignore_ascii_case(b"PING") {
        match params {
            [] => Reply::Simple("PONG"),
            [data] => Reply::Bulk(Some(data)),
            _ => arity,
        }
    } else if name.eq_ignore_ascii_case(b"SET") {
        if let [key, data, options @ ..] = params {
            match set_options(options) {
                Err(message) => Reply::Error(message),
                Ok(_) if pressure => return Err(Error::OutOfMemory),
                Ok((condition, ttl)) => {
                    if session
                        .set_with_options(key.clone(), data.clone(), condition, ttl)
                        .await?
                    {
                        Reply::Simple("OK")
                    } else {
                        Reply::Bulk(None)
                    }
                }
            }
        } else {
            arity
        }
    } else if name.eq_ignore_ascii_case(b"EXPIRE") {
        if let [key, raw] = params {
            match duration(raw, true) {
                Some(ttl) if !ttl.is_zero() && pressure => {
                    return Err(Error::OutOfMemory);
                }
                Some(ttl) => {
                    Reply::Integer(i64::from(session.change_ttl(key.clone(), Some(ttl)).await?))
                }
                None => Reply::Error("ERR value is not an integer or out of range"),
            }
        } else {
            arity
        }
    } else if name.eq_ignore_ascii_case(b"PERSIST") {
        if let [key] = params {
            Reply::Integer(i64::from(session.change_ttl(key.clone(), None).await?))
        } else {
            arity
        }
    } else if name.eq_ignore_ascii_case(b"TTL") || name.eq_ignore_ascii_case(b"PTTL") {
        if let [key] = params {
            Reply::Integer(
                session
                    .ttl(key.clone(), name.eq_ignore_ascii_case(b"PTTL"))
                    .await?,
            )
        } else {
            arity
        }
    } else if name.eq_ignore_ascii_case(b"GET") {
        if let [key] = params {
            value = session.get(key.clone()).await?;
            Reply::Bulk(value.as_deref())
        } else {
            arity
        }
    } else if name.eq_ignore_ascii_case(b"DEL") && params.len() == 1 {
        Reply::Integer(i64::from(session.del(params[0].clone()).await?))
    } else if name.eq_ignore_ascii_case(b"EXISTS") && params.len() == 1 {
        Reply::Integer(i64::from(session.exists(params[0].clone()).await?))
    } else if let Some(op) = batch_command(name) {
        if op == Batch::Set && !params.is_empty() && params.len().is_multiple_of(2) && pressure {
            return Err(Error::OutOfMemory);
        }
        match session.batch(op, params).await? {
            BatchReply::InvalidArguments => arity,
            BatchReply::CrossSlot => Reply::Error("CROSSSLOT keys belong to different shards"),
            BatchReply::TooLarge => Reply::Error("ERR MGET response too large"),
            BatchReply::Values(data) => {
                values = data;
                Reply::Values(&values)
            }
            BatchReply::Stored => Reply::Simple("OK"),
            BatchReply::Count(n) => Reply::Integer(n),
        }
    } else {
        Reply::Error("ERR unknown command")
    };
    // Only constant simple/error lines reach the encoder.
    reply
        .encode(out)
        .expect("static reply lines contain no CR or LF");
    Ok(())
}

fn recycle_reply(out: &mut BytesMut, limit: usize) {
    if out.capacity() > limit {
        *out = BytesMut::new();
    } else {
        out.clear();
    }
}

#[cfg(test)]
mod tests;
