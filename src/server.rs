//! Sequential RESP2 dispatch keeps effects and replies in connection order.
use beecache::{
    engine::{Error, tcp::Session},
    resp2::{Decoder, Reply},
};
use bytes::{Bytes, BytesMut};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};

const MAX_FRAME: usize = 1024 * 1024;
const MAX_ARGS: usize = 16;

pub async fn handle(mut socket: TcpStream, mut session: Session) {
    let mut decoder = Decoder::new(MAX_FRAME, MAX_ARGS);
    let mut buf = [0; 8192];
    let mut out = BytesMut::new();
    loop {
        let n = match socket.read(&mut buf).await {
            Ok(0) => {
                if decoder.finish().is_err() {
                    let _ = socket.write_all(b"-ERR truncated request\r\n").await;
                }
                return;
            }
            Ok(n) => n,
            Err(_) => return,
        };
        let mut input = &buf[..n];
        while !input.is_empty() {
            let args = match decoder.decode(&mut input) {
                Ok(Some(args)) => args,
                Ok(None) => break,
                Err(_) => {
                    let _ = socket.write_all(b"-ERR protocol error\r\n").await;
                    return;
                }
            };
            out.clear();
            if execute(&mut session, &args, &mut out).await.is_err() {
                let _ = socket.write_all(b"-ERR engine unavailable\r\n").await;
                return;
            }
            if socket.write_all(&out).await.is_err() {
                return;
            }
            // Avoid retaining a large GET response on an idle connection.
            if out.capacity() > buf.len() {
                out = BytesMut::new();
            }
        }
    }
}

async fn execute(session: &mut Session, args: &[Bytes], out: &mut BytesMut) -> Result<(), Error> {
    let Some((name, params)) = args.split_first() else {
        return Ok(());
    };
    let arity = Reply::Error("ERR wrong number of arguments");
    let value;
    let reply = if name.eq_ignore_ascii_case(b"PING") {
        match params {
            [] => Reply::Simple("PONG"),
            [data] => Reply::Bulk(Some(data)),
            _ => arity,
        }
    } else if name.eq_ignore_ascii_case(b"SET") {
        if let [key, data] = params {
            session.set(key.clone(), data.clone()).await?;
            Reply::Simple("OK")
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
    } else if name.eq_ignore_ascii_case(b"DEL") {
        if let [key] = params {
            Reply::Integer(i64::from(session.del(key.clone()).await?))
        } else {
            arity
        }
    } else if name.eq_ignore_ascii_case(b"EXISTS") {
        if let [key] = params {
            Reply::Integer(i64::from(session.exists(key.clone()).await?))
        } else {
            arity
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
