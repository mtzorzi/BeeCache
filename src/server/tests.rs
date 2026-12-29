use super::*;
use beecache::engine::Engine;
use std::time::Duration;
fn exchange(commands: &[&[&[u8]]], tail: &[u8], expected: &[u8]) {
    exchange_on(Engine::start(2, 1).unwrap(), commands, tail, expected, 1);
}

fn exchange_on(
    engine: Engine,
    commands: &[&[&[u8]]],
    tail: &[u8],
    expected: &[u8],
    connections: usize,
) {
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
                for _ in 0..connections {
                    let mut socket = TcpStream::connect(listener.address).await.unwrap();
                    socket.write_all(&input).await.unwrap();
                    socket.shutdown().await.unwrap();
                    let mut actual = Vec::new();
                    socket.read_to_end(&mut actual).await.unwrap();
                    assert_eq!(actual, expected);
                }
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
    exchange(&[&[b"SET",b"",b""],&[b"DEL"],&[b"EXISTS"],&[b"GET"],&[b"BAD"],&[b"GET",b""]],b"",b"+OK\r\n-ERR wrong number of arguments\r\n-ERR wrong number of arguments\r\n-ERR wrong number of arguments\r\n-ERR unknown command\r\n$0\r\n\r\n");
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

#[test]
fn budget_oom_keeps_local_and_routed_pipelines_alive() {
    use beecache::storage::{DEFAULT_TICK, Shard};
    let mut s = Shard::new();
    s.set(b"k", b"v").unwrap();
    let engine =
        Engine::start_with_budget(2, 1, DEFAULT_TICK, 2 * s.memory_usage().accounted_bytes)
            .unwrap();
    // Two consecutive connections on alternating workers exercise both paths for k.
    exchange_on(
        engine,
        &[
            &[b"SET", b"k", b"v"],
            &[b"SET", b"k", b"large", b"NX"],
            &[b"SET", b"k", b"large", b"XX"],
            &[b"EXPIRE", b"k", b"60"],
            &[b"GET", b"k"],
            &[b"TTL", b"k"],
            &[b"DEL", b"k"],
            &[b"PING"],
        ],
        b"",
        concat!(
            "+OK\r\n$-1\r\n",
            "-OOM command not allowed when used memory > 'maxmemory'.\r\n",
            "-OOM command not allowed when used memory > 'maxmemory'.\r\n",
            "$1\r\nv\r\n:-1\r\n:1\r\n+PONG\r\n"
        )
        .as_bytes(),
        2,
    );
}

#[test]
fn sieve_pipeline_preserves_hot_key_and_recovers_from_oom() {
    check_pipeline(beecache::storage::EvictionPolicy::Sieve(Default::default()));
}

#[test]
fn lru_pipeline_preserves_hot_key_and_recovers_from_oom() {
    check_pipeline(beecache::storage::EvictionPolicy::Lru);
}

fn check_pipeline(policy: beecache::storage::EvictionPolicy) {
    use beecache::storage::{DEFAULT_STORAGE_BYTES, DEFAULT_TICK, Shard};

    let mut probe = Shard::with_policy(DEFAULT_STORAGE_BYTES, policy).unwrap();
    for key in [b"a", b"b"] {
        probe.set(key, b"v").unwrap();
    }
    let budget = probe.memory_usage().accounted_bytes;
    let engine = Engine::start_with_policy(1, 1, DEFAULT_TICK, budget, policy).unwrap();
    exchange_on(
        engine,
        &[
            &[b"SET", b"a", b"v"],
            &[b"SET", b"b", b"v"],
            &[b"GET", b"a"],
            &[b"SET", b"c", b"v"],
            &[b"GET", b"b"],
            &[b"SET", b"a", &vec![1; budget + 1], b"XX"],
            &[b"GET", b"a"],
            &[b"GET", b"c"],
            &[b"PING"],
        ],
        b"",
        concat!(
            "+OK\r\n+OK\r\n$1\r\nv\r\n+OK\r\n$-1\r\n",
            "-OOM command not allowed when used memory > 'maxmemory'.\r\n",
            "$1\r\nv\r\n$1\r\nv\r\n+PONG\r\n"
        )
        .as_bytes(),
        1,
    );
}

#[test]
fn multi_owner_rejection_preserves_both_keys() {
    let engine = Engine::start(2, 1).unwrap();
    let client = engine.client();
    let a = b"a";
    let b = (0u32..)
        .map(u32::to_le_bytes)
        .find(|k| client.owner(k) != client.owner(a))
        .unwrap();
    let cross = "-CROSSSLOT keys belong to different shards\r\n";
    let expected = format!(
        "+OK\r\n+OK\r\n{}$1\r\nx\r\n$1\r\ny\r\n+PONG\r\n",
        cross.repeat(4)
    );
    exchange_on(
        engine,
        &[
            &[b"SET", a, b"x"],
            &[b"SET", &b, b"y"],
            &[b"MSET", a, b"1", &b, b"2"],
            &[b"MGET", a, &b],
            &[b"EXISTS", &b, a],
            &[b"DEL", a, &b],
            &[b"GET", a],
            &[b"GET", &b],
            &[b"PING"],
        ],
        b"",
        expected.as_bytes(),
        2,
    );
}

#[test]
fn multi_pipeline_local_and_remote() {
    let engine = Engine::start(2, 1).unwrap();
    let client = engine.client();
    let mut keys = (0u32..)
        .map(u32::to_le_bytes)
        .filter(|k| client.owner(k) == 1);
    let a = keys.next().unwrap();
    let b = keys.next().unwrap();
    let c = keys.next().unwrap();
    exchange_on(engine, &[
        &[b"SET",&a,b"old",b"EX",b"50"],
        &[b"mset",&a,b"first",&b,b"",&a,b"\xff\0"],
        &[b"PTTL",&a], &[b"mget",&b,&c,&a,&a],
        &[b"EXISTS",&a,&b,&c,&a], &[b"DEL",&a,&a,&b,&c],
        &[b"MGET",&a], &[b"PING"]
    ],b"", b"+OK\r\n+OK\r\n:-1\r\n*4\r\n$0\r\n\r\n$-1\r\n$2\r\n\xff\0\r\n$2\r\n\xff\0\r\n:3\r\n:2\r\n*1\r\n$-1\r\n+PONG\r\n", 2);
}

#[test]
fn multi_arity_and_reply_limit_keep_connection_usable() {
    let big = vec![0; MAX_FRAME / 2 + 1];
    exchange(&[&[b"SET",b"k",&big], &[b"MGET",b"k",b"k"], &[b"MGET"], &[b"MSET",b"k",b"v",b"x"], &[b"PING"]],
        b"", b"+OK\r\n-ERR MGET response too large\r\n-ERR wrong number of arguments\r\n-ERR wrong number of arguments\r\n+PONG\r\n");
}

#[test]
fn multi_oom_does_not_apply_prefix_or_close_pipeline() {
    use beecache::storage::{DEFAULT_TICK, Shard};
    let mut probe = Shard::new();
    probe.set(b"a", b"old").unwrap();
    let budget = probe.memory_usage().accounted_bytes;
    let engine = Engine::start_with_budget(1, 1, DEFAULT_TICK, budget).unwrap();
    exchange_on(engine, &[
        &[b"SET",b"a",b"old"],
        &[b"MSET",b"a",b"new",b"b",&vec![1;budget]],
        &[b"MGET",b"a",b"b"], &[b"PING"],
    ],b"",b"+OK\r\n-OOM command not allowed when used memory > 'maxmemory'.\r\n*2\r\n$3\r\nold\r\n$-1\r\n+PONG\r\n",1);
}

#[test]
fn resource_pressure_recovery_on_one_connection() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(5), async {
                let engine = Engine::start(1, 1).unwrap();
                let listener = engine
                    .listen(([127, 0, 0, 1], 0).into(), 1, |s, session| {
                        let mut command = 0;
                        serve(
                            s,
                            session,
                            2048,
                            1024,
                            move || {
                                command += 1;
                                (2..=7).contains(&command)
                            },
                            Access::new(None),
                            beecache::engine::stats::Connection::open(),
                        )
                    })
                    .await
                    .unwrap();
                let mut stream = TcpStream::connect(listener.address).await.unwrap();
                let requests = concat!(
                    "*3\r\n$3\r\nSET\r\n$1\r\nk\r\n$1\r\nv\r\n",
                    "*3\r\n$3\r\nSET\r\n$1\r\nk\r\n$1\r\nx\r\n",
                    "*3\r\n$4\r\nMSET\r\n$1\r\nk\r\n$1\r\nx\r\n",
                    "*3\r\n$6\r\nEXPIRE\r\n$1\r\nk\r\n$1\r\n5\r\n",
                    "*2\r\n$3\r\nGET\r\n$1\r\nk\r\n",
                    "*3\r\n$6\r\nEXPIRE\r\n$1\r\nk\r\n$1\r\n0\r\n",
                    "*2\r\n$3\r\nGET\r\n$1\r\nk\r\n",
                    "*3\r\n$3\r\nSET\r\n$1\r\nk\r\n$1\r\nz\r\n"
                );
                stream.write_all(requests.as_bytes()).await.unwrap();
                stream.shutdown().await.unwrap();
                let mut replies = String::new();
                stream.read_to_string(&mut replies).await.unwrap();
                let oom = "-OOM command not allowed when used memory > 'maxmemory'.\r\n";
                assert_eq!(
                    replies,
                    format!("+OK\r\n{}$1\r\nv\r\n:1\r\n$-1\r\n+OK\r\n", oom.repeat(3))
                );
                engine.shutdown().await.unwrap();
            })
            .await
            .unwrap();
        });
}

#[test]
fn pipeline_prefix_survives_terminal_errors() {
    let commands: &[&[&[u8]]] = &[&[b"PING"], &[b"BAD"], &[b"PING"]];
    for (tail, error) in [
        (b"*1\r\n$4\r\nPI".as_slice(), "truncated request"),
        (b"invalid\r\n*1\r\n$4\r\nPING\r\n", "protocol error"),
    ] {
        let expected = format!("+PONG\r\n-ERR unknown command\r\n+PONG\r\n-ERR {error}\r\n");
        exchange(commands, tail, expected.as_bytes());
    }
}

#[test]
fn deep_pipeline_crosses_read_and_reply_limits() {
    let value = vec![0xff; 513];
    let mut commands: Vec<&[&[u8]]> = Vec::new();
    let set: &[&[u8]] = &[b"SET", b"k", &value];
    let get: &[&[u8]] = &[b"GET", b"k"];
    commands.push(set);
    let mut expected = b"+OK\r\n".to_vec();
    for _ in 0..1024 {
        commands.push(get);
        expected.extend(b"$513\r\n");
        expected.extend(&value);
        expected.extend(b"\r\n");
    }
    exchange_on(Engine::start(2, 1).unwrap(), &commands, b"", &expected, 2);
}

#[test]
fn batch_limits_are_independent() {
    let now = Instant::now();
    let mut batch = ReplyBatch::default();
    for _ in 1..MAX_REPLIES {
        batch.append(b"+OK\r\n", now);
        assert!(!batch.full(now));
    }
    assert!(!batch.full(now + MAX_BATCH_TIME - Duration::from_nanos(1)));
    assert!(batch.full(now + MAX_BATCH_TIME));
    batch.append(b"+OK\r\n", now);
    assert!(batch.full(now));

    let mut batch = ReplyBatch::default();
    batch.append(&vec![0; MAX_BATCH_BYTES - 1], now);
    assert!(!batch.full(now));
    assert!(!batch.fits(b"ab"));
    assert!(batch.fits(b"a"));
    batch.append(b"a", now);
    assert!(batch.full(now));
    assert_eq!(batch.bytes.capacity(), MAX_BATCH_BYTES);
}

#[test]
fn incomplete_next_frame_does_not_delay_a_reply() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(5), async {
                let engine = Engine::start(1, 1).unwrap();
                let listener = engine
                    .listen(([127, 0, 0, 1], 0).into(), 1, handle)
                    .await
                    .unwrap();
                let mut client = TcpStream::connect(listener.address).await.unwrap();
                client
                    .write_all(b"*1\r\n$4\r\nPING\r\n*1\r\n$4\r\nPI")
                    .await
                    .unwrap();
                let mut reply = [0; 7];
                client.read_exact(&mut reply).await.unwrap();
                assert_eq!(&reply, b"+PONG\r\n");
                client.write_all(b"NG\r\n").await.unwrap();
                client.read_exact(&mut reply).await.unwrap();
                assert_eq!(&reply, b"+PONG\r\n");
                engine.shutdown().await.unwrap();
            })
            .await
            .unwrap();
        });
}

#[test]
fn blocked_batch_bounds_dispatch_and_disconnect_stops_it() {
    check_blocked_writer(
        b"*1\r\n$4\r\nPING\r\n".repeat(2 * MAX_REPLIES),
        b'+',
        MAX_REPLIES,
    );
}

#[test]
fn blocked_large_reply_stops_before_the_next_command() {
    let mut input = b"*2\r\n$4\r\nPING\r\n$16384\r\n".to_vec();
    input.extend([0xff; 16384]);
    input.extend_from_slice(b"\r\n*1\r\n$4\r\nPING\r\n");
    check_blocked_writer(input, b'$', 1);
}

fn check_blocked_writer(requests: Vec<u8>, prefix: u8, limit: usize) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(5), async {
                let engine = Engine::start(1, 1).unwrap();
                let listener = engine
                    .listen(([127, 0, 0, 1], 0).into(), 1, move |mut socket, session| {
                        let requests = requests.clone();
                        async move {
                            // Force a short write followed by Pending, independent of TCP buffer sizes.
                            let (writer, mut reader) = tokio::io::duplex(1);
                            let calls = std::cell::Cell::new(0u8);
                            let mut handler = pin!(serve(
                                tokio::io::join(&requests[..], writer),
                                session,
                                1024,
                                1024,
                                || {
                                    calls.set(calls.get() + 1);
                                    false
                                },
                                Access::new(None),
                                Connection::open()
                            ));
                            let first = poll_fn(|cx| Poll::Ready(handler.as_mut().poll(cx))).await;
                            assert!(first.is_pending());
                            let before = calls.get();
                            assert_eq!(reader.read_u8().await.unwrap(), prefix);
                            drop(reader);
                            handler.await;
                            socket.write_all(&[before, calls.get()]).await.unwrap();
                        }
                    })
                    .await
                    .unwrap();
                let mut client = TcpStream::connect(listener.address).await.unwrap();
                let mut counts = [0; 2];
                client.read_exact(&mut counts).await.unwrap();
                assert!((1..=limit as u8).contains(&counts[0]));
                assert_eq!(counts[0], counts[1]);
                engine.shutdown().await.unwrap();
            })
            .await
            .unwrap();
        });
}

#[test]
fn pending_owner_cannot_hold_earlier_replies() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let mut batch = ReplyBatch::default();
            batch.append(b"+OK\r\n", Instant::now());
            batch.append(b":1\r\n", Instant::now());
            let (mut server, mut peer) = tokio::io::duplex(32);
            let (release, wait) = tokio::sync::oneshot::channel();
            let traffic = Connection::open();
            let mut command = pin!(batch.complete(wait, &mut server, &traffic));
            let first = poll_fn(|cx| Poll::Ready(command.as_mut().poll(cx))).await;
            assert!(first.is_pending());
            let mut buf = [0; 9];
            tokio::time::timeout(Duration::from_secs(2), peer.read_exact(&mut buf))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(&buf, b"+OK\r\n:1\r\n");
            release.send(42).unwrap();
            assert_eq!(command.await.unwrap().0.unwrap(), 42);
        });
}

#[test]
fn reply_capacity_tracks_demand_and_drops_oversized_buffers() {
    for limit in [2048, 4096, 8192] {
        let mut out = BytesMut::new();
        assert_eq!(out.capacity(), 0);
        for size in [64, limit / 2] {
            let value = vec![0xff; size];
            Reply::Bulk(Some(&value)).encode(&mut out).unwrap();
            let capacity = out.capacity();
            assert!((out.len()..=limit).contains(&capacity));
            let ptr = out.as_ptr();
            recycle_reply(&mut out, limit);
            for _ in 0..2 {
                for reply in [Reply::Simple("OK"), Reply::Bulk(Some(&value))] {
                    assert!(out.is_empty());
                    reply.encode(&mut out).unwrap();
                    assert_eq!(out.as_ptr(), ptr);
                    assert_eq!(out.capacity(), capacity);
                    recycle_reply(&mut out, limit);
                }
            }
        }
        for size in [limit, MAX_FRAME] {
            Reply::Bulk(Some(&vec![0; size])).encode(&mut out).unwrap();
            assert!(out.len() > limit);
            recycle_reply(&mut out, limit);
            assert_eq!(out.capacity(), 0);
        }
    }
}

#[test]
fn retention_uses_the_planned_limit_including_equality() {
    let mut out = BytesMut::with_capacity(4096);
    let capacity = out.capacity();
    recycle_reply(&mut out, capacity);
    assert_eq!(out.capacity(), capacity);
    recycle_reply(&mut out, capacity - 1);
    assert_eq!(out.capacity(), 0);
}

#[test]
fn binary_set_get_depths_reuse_one_session_on_both_routes() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(10), async {
                let engine = Engine::start(2, 1).unwrap();
                let listener = engine
                    .listen(([127, 0, 0, 1], 0).into(), 2, handle)
                    .await
                    .unwrap();
                // Round-robin connections with the same key exercise both routes.
                let mut a = TcpStream::connect(listener.address).await.unwrap();
                let mut b = TcpStream::connect(listener.address).await.unwrap();
                for depth in [1, 4, 16, 32, 64] {
                    for socket in [&mut a, &mut b] {
                        for size in [64, 1024, 32 * 1024, 64] {
                            let value = b"\0\xff\r\n".repeat(size / 4);
                            let mut bulk = format!("${size}\r\n").into_bytes();
                            bulk.extend_from_slice(&value);
                            bulk.extend_from_slice(b"\r\n");
                            socket
                                .write_all(b"*3\r\n$3\r\nSET\r\n$1\r\nk\r\n")
                                .await
                                .unwrap();
                            socket.write_all(&bulk).await.unwrap();
                            let mut ok = [0; 5];
                            socket.read_exact(&mut ok).await.unwrap();
                            assert_eq!(&ok, b"+OK\r\n");
                            let get = b"*2\r\n$3\r\nGET\r\n$1\r\nk\r\n";
                            socket.write_all(&get.repeat(depth)).await.unwrap();
                            let mut reply = vec![0; bulk.len()];
                            for _ in 0..depth {
                                socket.read_exact(&mut reply).await.unwrap();
                                assert_eq!(reply, bulk);
                            }
                        }
                    }
                }
                engine.shutdown().await.unwrap();
            })
            .await
            .unwrap();
        });
}

#[test]
fn maximum_wire_frame_then_small_reply_then_overflow() {
    let overhead = b"*2\r\n$4\r\nPING\r\n$1048576\r\n\r\n".len();
    let data = vec![0xff; MAX_FRAME - overhead];
    let mut expected = format!("${}\r\n", data.len()).into_bytes();
    expected.extend_from_slice(&data);
    expected.extend_from_slice(b"\r\n+PONG\r\n-ERR protocol error\r\n");
    let overflow = format!("*2\r\n$4\r\nPING\r\n${}\r\n", data.len() + 1);
    exchange(
        &[&[b"PING", &data], &[b"PING"]],
        overflow.as_bytes(),
        &expected,
    );
}
