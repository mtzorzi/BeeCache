use super::*;
use beecache::engine::Engine;
use std::time::Duration;
fn exchange(commands: &[&[&[u8]]], tail: &[u8], expected: &[u8]) {
    let mut input = Vec::new();
    for args in commands {
        input.extend(format!("*{}\r\n", args.len()).as_bytes());
        for arg in *args {
            input.extend(format!("${}\r\n", arg.len()).as_bytes());
            input.extend_from_slice(arg);
            input.extend(b"\r\n");
        }
    }
    input.extend(tail);
    let engine = Engine::start(2, 1).unwrap();
    tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .unwrap()
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(5), async {
                let listener = engine
                    .listen(([127, 0, 0, 1], 0).into(), 1, handle)
                    .await
                    .unwrap();
                let mut socket = TcpStream::connect(listener.address).await.unwrap();
                socket.write_all(&input).await.unwrap();
                socket.shutdown().await.unwrap();
                let mut actual = Vec::new();
                socket.read_to_end(&mut actual).await.unwrap();
                assert_eq!(actual, expected);
                engine.shutdown().await.unwrap();
            })
            .await
            .unwrap();
        });
}

#[test]
fn ordered_binary_pipeline() {
    exchange(
        &[
            &[b"pInG"],
            &[b"PING", b"\0\xff"],
            &[b"set", b"\xff", b"\0\r\n"],
            &[b"GET", b"\xff"],
            &[b"EXISTS", b"\xff"],
            &[b"DEL", b"\xff"],
            &[b"DEL", b"\xff"],
            &[b"GET", b"\xff"],
        ],
        b"",
        b"+PONG\r\n$2\r\n\0\xff\r\n+OK\r\n$3\r\n\0\r\n\r\n:1\r\n:1\r\n:0\r\n$-1\r\n",
    );
}
#[test]
fn command_errors_preserve_empty_entry() {
    exchange(&[&[b"SET",b"",b""],&[b"DEL",b"",b"b"],&[b"EXISTS",b"",b"b"],&[b"GET"],&[b"BAD"],&[b"GET",b""]],b"",b"+OK\r\n-ERR wrong number of arguments\r\n-ERR wrong number of arguments\r\n-ERR wrong number of arguments\r\n-ERR unknown command\r\n$0\r\n\r\n");
}
#[test]
fn framing_errors() {
    exchange(&[], b"*1\r\n$4\r\nPI", b"-ERR truncated request\r\n");
    exchange(&[], b"*1\r\n$1048576\r\n", b"-ERR protocol error\r\n");
    exchange(
        &[],
        b"invalid\r\n*1\r\n$4\r\nPING\r\n",
        b"-ERR protocol error\r\n",
    );
}
