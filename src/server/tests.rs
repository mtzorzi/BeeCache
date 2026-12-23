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

#[test]
fn expiration_pipeline_and_immediate_deletion() {
    exchange(&[
        &[b"TTL",b"k"], &[b"EXPIRE",b"k",b"42"], &[b"PERSIST",b"k"],
        &[b"SET",b"k",b"v",b"ex",b"3600"], &[b"persist",b"k"], &[b"PERSIST",b"k"],
        &[b"PTTL",b"k"], &[b"expire",b"k",b"60"], &[b"SET",b"k",b"plain"],
        &[b"TTL",b"k"], &[b"EXPIRE",b"k",b"-1"], &[b"GET",b"k"],
        &[b"SET",b"\0",b"",b"PX",b"60000"], &[b"EXPIRE",b"\0",b"0"],
        &[b"pttl",b"\0"], &[b"EXISTS",b"\0"], &[b"DEL",b"\0"]
    ],b"",b":-2\r\n:0\r\n:0\r\n+OK\r\n:1\r\n:0\r\n:-1\r\n:1\r\n+OK\r\n:-1\r\n:1\r\n$-1\r\n+OK\r\n:1\r\n:-2\r\n:0\r\n:0\r\n");
}

#[test]
fn invalid_expiration_preserves_entry_and_connection() {
    for arg in [
        b"0".as_slice(),
        b"-1",
        b"1.1",
        b"+3",
        b"01",
        b"",
        b"\xff",
        b"9223372036854775808",
    ] {
        let mut reply = b"+OK\r\n".to_vec();
        if arg == b"0" || arg == b"-1" {
            reply.extend(b"-ERR invalid expire time in 'set' command\r\n");
        } else {
            reply.extend(b"-ERR value is not an integer or out of range\r\n");
        }
        reply.extend(b"$1\r\nv\r\n:1\r\n");
        exchange(
            &[
                &[b"SET", b"k", b"v", b"PX", b"60000"],
                &[b"SET", b"k", b"x", b"PX", arg],
                &[b"GET", b"k"],
                &[b"PERSIST", b"k"],
            ],
            b"",
            &reply,
        );
    }
    exchange(&[&[b"EXPIRE",b"k",b"9223372036854775807"],&[b"SET",b"k",b"v",b"EX",b"1",b"PX",b"1"],&[b"TTL"],&[b"PING"]],b"",b"-ERR value is not an integer or out of range\r\n-ERR syntax error\r\n-ERR wrong number of arguments\r\n+PONG\r\n");
}

#[test]
fn conditional_binary_set_in_both_option_orders() {
    exchange(
        &[
            &[b"SET", b"\xff\0", b"missing", b"xX"],
            &[b"SET", b"\xff\0", b"", b"nX", b"ex", b"60"],
            &[b"SET", b"\xff\0", b"lost", b"NX"],
            &[b"GET", b"\xff\0"],
            &[b"PERSIST", b"\xff\0"],
            &[b"SET", b"\xff\0", b"\0\xff", b"px", b"60000", b"Xx"],
            &[b"GET", b"\xff\0"],
            &[b"SET", b"\xff\0", b"new", b"XX"],
            &[b"PTTL", b"\xff\0"],
            &[b"DEL", b"\xff\0"],
            &[b"SET", b"\xff\0", b"last", b"EX", b"60", b"NX"],
        ],
        b"",
        b"$-1\r\n+OK\r\n$-1\r\n$0\r\n\r\n:1\r\n+OK\r\n$2\r\n\0\xff\r\n+OK\r\n:-1\r\n:1\r\n+OK\r\n",
    );
}

#[test]
fn invalid_options_do_not_write_or_close_connection() {
    exchange(
        &[
            &[b"SET", b"k", b"v", b"EX", b"60"],
            &[b"SET", b"k", b"x", b"XX", b"NX"],
            &[b"SET", b"k", b"x", b"NX", b"nx"],
            &[b"SET", b"k", b"x", b"XX", b"EX", b"60", b"XX"],
            &[b"SET", b"k", b"x", b"XX", b"PX"],
            &[b"SET", b"k", b"x", b"XX", b"GET"],
            &[b"SET", b"k", b"x", b"NX", b"EX", b"0"],
            &[b"GET", b"k"],
            &[b"PERSIST", b"k"],
            &[b"PING"],
        ],
        b"",
        b"+OK\r\n-ERR syntax error\r\n-ERR syntax error\r\n-ERR syntax error\r\n\
          -ERR syntax error\r\n-ERR syntax error\r\n-ERR invalid expire time in 'set' command\r\n\
          $1\r\nv\r\n:1\r\n+PONG\r\n",
    );
}
