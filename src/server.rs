//! Sequential RESP2 dispatch keeps effects and replies in connection order.
use crate::security::{Access, Security};
use beecache::{
    engine::{Batch, BatchReply, Error, SetCondition, tcp::Session},
    resp2::{Decoder, Reply},
};
use bytes::{Bytes, BytesMut};
use std::time::Duration;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpStream,
};

const MAX_FRAME: usize = 1024 * 1024;
const MAX_ARGS: usize = 16;

#[cfg(test)]
pub async fn handle(socket: TcpStream, session: Session) {
    handle_sized(socket, session, 8192, Security::default()).await
}

pub async fn handle_sized(
    socket: TcpStream,
    session: Session,
    max_read: usize,
    security: Security,
) {
    let traffic = beecache::engine::stats::Connection::open();
    let access = Access::new(security.password);
    if let Some(acceptor) = security.tls {
        if let Ok(Ok(mut tls)) =
            tokio::time::timeout(Duration::from_secs(5), acceptor.accept(socket)).await
        {
            serve(
                &mut tls,
                session,
                max_read,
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

async fn serve(
    mut socket: impl AsyncRead + AsyncWrite + Unpin,
    mut session: Session,
    max_read: usize,
    mut pressure: impl FnMut() -> bool,
    mut access: Access,
    traffic: beecache::engine::stats::Connection,
) {
    let mut deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let mut decoder = Decoder::new(MAX_FRAME, MAX_ARGS);
    let mut buf = vec![0; 1024];
    let mut out = BytesMut::new();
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
                    let message = b"-ERR protocol error\r\n";
                    if send(&mut socket, message).await.is_ok() {
                        traffic.bytes(0, message.len());
                    }
                    return;
                }
            };
            out.clear();
            let start = std::time::Instant::now();
            let was_locked = access.locked;
            let result = if let Some(reply) = access.check(&args) {
                reply.encode(&mut out).expect("static AUTH reply");
                if !was_locked && access.locked {
                    deadline = tokio::time::Instant::now() + Duration::from_secs(10);
                }
                Ok(())
            } else {
                execute(&mut session, &args, &mut out, pressure()).await
            };
            traffic.record(
                args.first().map(|s| s.as_ref()),
                result.is_err() || out.first() == Some(&b'-'),
                start.elapsed(),
            );
            if let Err(err) = result {
                let message: &[u8] = match err {
                    Error::InvalidExpiration => b"-ERR invalid expire time\r\n",
                    Error::OutOfMemory => {
                        b"-OOM command not allowed when used memory > 'maxmemory'.\r\n"
                    }
                    _ => {
                        let message = b"-ERR engine unavailable\r\n";
                        if send(&mut socket, message).await.is_ok() {
                            traffic.bytes(0, message.len());
                        }
                        return;
                    }
                };
                if send(&mut socket, message).await.is_err() {
                    return;
                }
                traffic.bytes(0, message.len());
                continue;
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
            // Avoid retaining a large GET response on an idle connection.
            if out.capacity() > buf.len() {
                out = BytesMut::new();
            }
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

#[cfg(test)]
mod tests;
