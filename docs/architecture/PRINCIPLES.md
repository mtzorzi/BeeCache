# Golden principles

Use these review questions with the [current map](MAP.md) and [accepted decisions](../adr/README.md).
A passing check covers a specific failure mode. Review the last column independently.

| Principle and ADR | Example regression | Evidence to run | Review question |
| --- | --- | --- | --- |
| Keep shard ownership local (003, 004) | A task holds a RefCell borrow through an await | `./scripts/architecture.sh` | Can any reference or lock couple workers? |
| Preserve the direct path (008) | Local GET waits for a saturated inbox | `cargo test --locked tcp_local_path_bypasses_saturated_queue` | Is the session making the routing decision before enqueue? |
| Bound admission and preserve shutdown (005, 008) | A waiting producer prevents the last receive | `cargo test --locked shutdown_drains_accepted_commands_and_rejects_waiters` | Who releases capacity if the caller disappears? |
| Preserve binary identity (002, 004) | Empty values become null or payload CRLF splits a frame | `cargo test --locked resp2::tests` | Can a small stored slice retain an entire receive buffer? |
| Preserve command order and scope (002, 008) | A failed multi-key DEL mutates its first key | `cargo test --locked --bin beecache` | Can a later command run before a remote write completes? |
| Keep conditional writes atomic (002, 003, 006) | Two NX writers both succeed | `cargo test --locked exactly_one_concurrent_nx_wins` | Can another write run between the condition and the update? |
| Separate logical expiry from physical cleanup (006) | A stale event deletes a renewed value | `cargo test --locked expiration_tests` | Do expired keys appear absent before the next tick? |
| Exact owner-local recency (007) | Moving a slot leaves a stale row position | `cargo test --locked lru` | Do both links and the moved key agree after removal? |
| Protect live data on failed admission (004, 005, 007) | A large replacement deletes victims before discovering a deficit | `cargo test --locked sieve` | Are victims bounded, the target protected and all index charges retired exactly once? |
| Keep telemetry bounded (009, 010) | A user command becomes a label | `cargo test --locked bounded_command_labels` | Are probe work and request data isolated from snapshots? |
| Gate every RESP2 frame (010) | A later pipelined SET bypasses failed AUTH | `python3 -B scripts/check_transport.py` | Does AUTH work independently of TLS? Do wrong credentials, invalid TLS settings and plaintext on a TLS listener fail closed? |
| Bound exposure (010) | A configuration opens the listener on all interfaces | `cargo test --locked tcp_loopback_only_and_bind_errors` | Do error paths disclose keys, values or credentials? |
| Keep the build open and safe (000, 003) | A new dependency changes licenses or enables another runtime | `./scripts/check-local.sh` | Were sources, notices and resolved features reviewed? |
| Match claims to evidence (011) | PING timing is presented as GET throughput | Inspect [measurement scope](../development/HARNESS.md) and [client](../../scripts/harness.py) | Did the workload reach the claimed subsystem on controlled hardware? |

For a new exception, identify the affected ADR and discuss it with the maintainer.
When adding a regression test, confirm the filter actually ran the intended test.
