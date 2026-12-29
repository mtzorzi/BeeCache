use super::*;

const REQUEST: &[u8] = b"*3\r\n$3\r\nSET\r\n$4\r\n\0\xff\r\n\r\n$0\r\n\r\n";
const PING: &[u8] = b"*1\r\n$4\r\nPING\r\n";

#[test]
fn every_split_preserves_binary_and_empty_arguments() {
    for i in 0..REQUEST.len() {
        let mut decoder = Decoder::new(REQUEST.len(), 3);
        let mut first = &REQUEST[..i];
        assert_eq!(decoder.decode(&mut first), Ok(None));
        assert!(first.is_empty());
        let mut rest = &REQUEST[i..];
        let args = decoder.decode(&mut rest).unwrap().unwrap();
        assert!(rest.is_empty());
        assert_eq!(
            args,
            [
                Bytes::from_static(b"SET"),
                Bytes::from_static(b"\0\xff\r\n"),
                Bytes::new()
            ]
        );
        decoder.finish().unwrap();
    }
}

#[test]
fn byte_at_a_time_and_reused_input() {
    let mut decoder = Decoder::new(100, 1);
    let mut result = None;
    for byte in PING {
        let buf = [*byte];
        assert!(result.is_none());
        result = decoder.decode(&mut buf.as_slice()).unwrap();
    }
    assert_eq!(result.unwrap()[0], b"PING"[..]);
}

#[test]
fn pipeline_resets_budget_and_leaves_tail() {
    let mut decoder = Decoder::new(REQUEST.len(), 3);
    let data = [REQUEST, PING, b"*1"].concat();
    let mut input = data.as_slice();
    for name in ["SET", "PING"] {
        assert_eq!(decoder.decode(&mut input).unwrap().unwrap()[0], name);
    }
    assert_eq!(input, b"*1");
    assert_eq!(decoder.decode(&mut input), Ok(None));
    assert_eq!(decoder.finish(), Err(Error::Truncated));
}

#[test]
fn eof_at_each_partial_position() {
    for i in 1..REQUEST.len() {
        let mut decoder = Decoder::new(100, 3);
        decoder.decode(&mut &REQUEST[..i]).unwrap();
        assert_eq!(decoder.finish(), Err(Error::Truncated));
    }
    Decoder::new(100, 3).finish().unwrap();
}

#[test]
fn invalid_syntax_and_terminators() {
    for mut input in [
        &b"PING\r\n"[..],
        b"*0\r\n",
        b"*-1\r\n",
        b"*\r\n",
        b"*+2\r\n",
        b"*1\n",
        b"*1\rX",
        b"*1\r\n:3\r\n",
        b"*1\r\n*1\r\n",
        b"*1\r\n$-1\r\n",
        b"*1\r\n$1\r\nX\n",
        b"*1\r\n$0\r\n\r!",
        b"*1\r\n$ 2\r\n",
    ] {
        assert_eq!(
            Decoder::new(100, 3).decode(&mut input),
            Err(Error::InvalidFrame)
        );
    }
}

#[test]
fn limits_and_overflow_before_payload_allocation() {
    assert_eq!(
        Decoder::new(100, 2).decode(&mut &REQUEST[..]),
        Err(Error::TooManyArguments)
    );
    assert_eq!(
        Decoder::new(PING.len() - 1, 1).decode(&mut &PING[..]),
        Err(Error::FrameTooLarge)
    );
    for mut input in [
        &b"*18446744073709551616\r\n"[..],
        b"*1\r\n$18446744073709551615\r\n",
        b"*1\r\n$999999999\r\n",
    ] {
        let mut decoder = Decoder::new(1024, 3);
        assert_eq!(decoder.decode(&mut input), Err(Error::FrameTooLarge));
        assert_eq!(decoder.payload.capacity(), 0);
    }
}

#[test]
fn reply_wire_format() {
    let mut out = BytesMut::new();
    for reply in [
        Reply::Simple("OK"),
        Reply::Error("ERR invalid"),
        Reply::Integer(i64::MIN),
        Reply::Bulk(None),
        Reply::Bulk(Some(b"")),
        Reply::Bulk(Some(b"\0\xff\r\n")),
    ] {
        reply.encode(&mut out).unwrap();
    }
    assert_eq!(
        &out[..],
        b"+OK\r\n-ERR invalid\r\n:-9223372036854775808\r\n$-1\r\n$0\r\n\r\n$4\r\n\0\xff\r\n\r\n"
    );
}

#[test]
fn bulk_reservation_includes_the_delimiter_across_decimal_widths() {
    for size in [0, 9, 10, 64, 99, 100, 999, 1000, 1024, 4096, 65536] {
        let value = vec![0xff; size];
        let mut out = BytesMut::from(&b"*1\r\n"[..]);
        let header = format!("*1\r\n${size}\r\n");
        Reply::Bulk(Some(&value)).encode(&mut out).unwrap();
        let payload_end = header.len() + size;
        assert_eq!(&out[..header.len()], header.as_bytes());
        assert_eq!(&out[header.len()..payload_end], &value);
        assert_eq!(&out[payload_end..], b"\r\n");
        if size >= 64 {
            // A second growth for the delimiter used to double the capacity.
            assert!(out.capacity() < 2 * payload_end);
        }
    }
}

#[test]
fn rejects_line_injection_without_partial_output() {
    let mut out = BytesMut::from(&b"+OK\r\n"[..]);
    for reply in [Reply::Simple("X\rY"), Reply::Error("ERR\n+OK")] {
        assert_eq!(reply.encode(&mut out), Err(Error::InvalidLine));
        assert_eq!(&out[..], b"+OK\r\n");
    }
}

#[test]
fn loopback_pipeline_returns_argument_counts_in_order() {
    use crate::engine::Engine;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpStream,
        runtime::Builder,
        time::{Duration, timeout},
    };
    let engine = Engine::start(2, 2).unwrap();
    Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .unwrap()
        .block_on(async {
            timeout(Duration::from_secs(5), async {
                // Test-only handler exercises framing independently of command dispatch.
                let listener = engine
                    .listen(([127, 0, 0, 1], 0).into(), 1, |mut stream, _| async move {
                        let mut decoder = Decoder::new(64, 3);
                        let mut buf = [0; 5];
                        let mut out = BytesMut::new();
                        loop {
                            let n = stream.read(&mut buf).await.unwrap();
                            if n == 0 {
                                decoder.finish().unwrap();
                                return;
                            }
                            let mut input = &buf[..n];
                            while let Some(args) = decoder.decode(&mut input).unwrap() {
                                Reply::Integer(args.len() as i64).encode(&mut out).unwrap();
                            }
                            stream.write_all(&out).await.unwrap();
                            out.clear();
                        }
                    })
                    .await
                    .unwrap();
                let mut socket = TcpStream::connect(listener.address).await.unwrap();
                socket.write_all(&[REQUEST, PING].concat()).await.unwrap();
                socket.shutdown().await.unwrap();
                let mut replies = [0; 8];
                socket.read_exact(&mut replies).await.unwrap();
                assert_eq!(&replies, b":3\r\n:1\r\n");
                assert_eq!(socket.read(&mut [0]).await.unwrap(), 0);
                engine.shutdown().await.unwrap();
            })
            .await
            .unwrap();
        });
}
