# BeeCache architecture map

The [library entry point](../../src/lib.rs) exports engine, storage and RESP2. The [ADR index](../adr/README.md) also
includes planned capabilities. Update this map when moving ownership or a boundary.

```mermaid
flowchart TD
    A[main] --> B[Engine start]
    B --> C[Worker 0 listener]
    C -->|round robin| D[Worker LocalSet and TCP session]
    D --> E[RESP2 decoder]
    E --> F[Sequential command dispatch]
    F -->|PING| H[Reply encoder]
    F -->|key| G{Owner local?}
    G -->|yes| I[Direct shard access]
    G -->|no| J[Bounded owner queue]
    J --> K[Owner shard]
    K -->|oneshot| H
    I --> H
    H --> D
```

| Boundary | Implementation | Evidence | ADRs |
| --- | --- | --- | --- |
| Process and lifecycle | [main](../../src/main.rs), [Engine](../../src/engine.rs) | [release smoke](../../scripts/harness.py) | 003, 005, 010 |
| Listener, socket transfer and sessions | [tcp](../../src/engine/tcp.rs) | [loopback tests](../../src/engine/tests.rs) | 003, 008 |
| Framing and encoding | [resp2](../../src/resp2.rs) | [split and EOF tests](../../src/resp2/tests.rs) | 002, 010 |
| Parser conformance | [stable](../../tests/resp2.rs), [fuzz](../../fuzz/fuzz_targets/resp2.rs), [shared assertions](../../tests/support/framing.rs) | [TCP](../../scripts/check_parser.py), [campaign](../../scripts/check_fuzz.py) | 002, 011 |
| Sequential dispatch | [server](../../src/server.rs) | [pipeline tests](../../src/server/tests.rs) | 002, 008 |
| Routing and bounded admission | [Client and Router](../../src/engine.rs) | [shutdown tests](../../src/engine/tests.rs) | 003, 008 |
| Binary entry ownership | [Shard and tests](../../src/storage.rs) | borrowed reads, owned writes | 004 |
| Admission policies | [Owner admission](../../src/storage/budget.rs), [configuration](../../src/main.rs) | `cargo test --locked budget` | 003, 004, 005, 006, 007 |
| Exact LRU | [Recency list](../../src/storage/lru.rs) | [Model and pressure tests](../../src/storage/lru/tests.rs), `cargo test --locked lru` | 003, 004, 005, 006, 007 |
| SIEVE | [Order and hand](../../src/storage/sieve.rs) | [Pressure tests](../../src/storage/sieve/tests.rs), `cargo test --locked sieve` | 003, 004, 005, 006, 007 |
| Physical shard usage | [Accounting](../../src/storage/accounting.rs), [model](MEMORY.md) | `cargo test --locked accounting` | 003, 004, 005, 006, 007 |
| Expiration | [Shard](../../src/storage.rs), [wheel](../../src/storage/wheel.rs) | [worker timers](../../src/engine/tests.rs), [protocol](../../src/server/tests.rs) | 002, 004, 006 |
| Engineering checks | [local gate](../../scripts/check-local.sh), [security](../../scripts/security.sh), [policy](../../deny.toml) | [harness](../development/HARNESS.md) | 000, 011 |

## Observability

[Worker counters](../../src/engine/stats.rs) live on dedicated threads.
Each owner publishes one copy per second under a short per-worker lock.
The [management listener](../../src/management.rs) serves a cached
[Prometheus report](../../src/management/metrics.rs) through a watch channel.
Scrapes never occupy a worker queue. Each HTTP connection serves one GET,
with eight active handlers, 8 KiB of request headers, 32 header fields and
a two-second total deadline. No request bodies or keep-alive.

The resource monitor samples at roughly one-second intervals. Missing
workers, worker snapshots aged at least three seconds or memory pressure
withdraw readiness. Three consecutive samples with all connection permits
in use or any full inbox also withdraw readiness. A healthy sample clears
the streak. Reports expire after four seconds. Health remains independent
of those checks. Readiness is a sampled signal, not a reservation.

All metrics use the `beecache_` prefix. Worker labels are numeric indices.
Command labels use a fixed vocabulary with other and invalid fallbacks.

| Series | Meaning |
| --- | --- |
| commands_total, errors_total, command_duration_seconds | Connection worker dispatch including remote waits and encoding, excluding socket writes. Framing errors count as invalid with zero duration. Histogram buckets are cumulative. |
| connections, connections_total, received_bytes_total, sent_bytes_total | Active handlers, opened handlers, bytes read and successfully flushed output on RESP2 sockets |
| hits_total, misses_total | Owner lookups by GET, EXISTS and their multi-key variants, including duplicate occurrences |
| expired_total, evicted_total | Physical expiry removals or reuse and live policy victims. Immediate EXPIRE is a deletion. |
| objects, accounted_bytes, payload_bytes, shard_budget_bytes | Per-owner physical occupancy and storage limits. Compare owners for imbalance. |
| queue_free_slots, queue_capacity, snapshot_age_seconds | Available permits, configured per-worker capacity and sample age at report generation |
| memory_target_bytes, storage_budget_bytes, available_memory_bytes | Startup process target, storage allowance and sampled headroom |
| process_resident_memory_bytes, cgroup_memory_current_bytes | Linux VmRSS and first visible memory controller usage (possibly shared). Unavailable samples are omitted. |
| workers, read_buffer_limit_bytes, reply_buffer_limit_bytes, connection_limit, ready, memory_pressure | Effective configuration and admission signals |

## RESP2 transport and authentication

[Security configuration](../../src/security.rs) loads credentials before
binding. Only booleans enter the configuration event. Each connection
owns an Access state. The [handler](../../src/server.rs) accepts either
plain TCP or a rustls stream and explicitly flushes each output batch. The password
source and TLS identity are independent. A plain connection can require AUTH.
When TLS is configured, the same listener never accepts plaintext.
The handler gates each decoded frame before pressure handling, routing and storage access.
Only AUTH can unlock a protected session. Later frames in the same read
observe the result immediately. The comparison uses fixed-size length-prefixed
buffers and subtle. Zeroizing buffers cover configured and comparison
material. The environment and generic RESP2 buffers can retain copies.

The listener permit spans handshake, AUTH and the session. A handshake
failure closes the socket. A failed reauthentication starts a new deadline
only when leaving the authenticated state. Management and the in-process
Rust API remain separate. RESP2 byte counters describe application data
before encryption or after decryption. AUTH has a fixed command label.

## Follow a GET

1. The [startup planner](../../src/resources.rs) combines
   [Linux discovery](../../src/resources/linux.rs) with
   [resource options](../../src/resources/config.rs). Test with
   `cargo test --locked resource_`. Worker zero binds
   loopback, normally port 6379. A semaphore limits active sessions per
   listener. The accepting worker hands a nonblocking socket to the chosen
   worker for registration with its I/O driver. Connection assignment is
   independent of the randomized key hash.
2. Each OS thread runs one current-thread Tokio runtime and LocalSet.
   The handler reads up to 8192 bytes at a time. The decoder retains partial
   state, caps the wire frame at 1 MiB and allows at most 16 arguments.
   The next request waits for the current effect and reply encoding.
   The session can group replies from this read. See [PERF-001](../plans/PERF-001-resp2-batching.md).
3. Session::get checks the owner. Local access clones the stored Bytes while
   borrowing the worker's Rc<RefCell<Shard>>. The borrow ends before any await.
   Remote access calls Client::get. Router selects an owner, admission waits
   for its semaphore, and the queued command carries a oneshot reply sender.
   The owner releases the queue slot on receive. No shard reference crosses threads.
4. The connection worker encodes a missing value as a null bulk string and
   an empty value as a zero-length bulk string. After copying or sending a
   reply it recycles the [encoder](../plans/PERF-002-buffer-reuse.md)
   independently of the read window. A framing failure ends the
   connection. A valid frame with a command error permits another command.

## Multi-key execution

[Session](../../src/engine/tcp.rs) checks arity and routes keys only.
Mixed owners return CROSSSLOT before enqueue or shard access.
[Batch execution](../../src/engine/batch.rs) uses one direct borrow or
one queued command with one reply. A single time sample covers all keys.
No await separates validation on the owner from commit. Cancellation after
enqueue drops only the reply. The connection awaits the complete RESP2
array or command error before advancing. Run `cargo test --locked multi_`.

## Conditional writes

[Dispatch](../../src/server.rs) validates the complete SET option list.
[Session](../../src/engine/tcp.rs) calls the local shard directly or sends
one [Set command](../../src/engine.rs) to the owner. The
[shard](../../src/storage.rs) samples monotonic time once for both the
condition and the new deadline. No await separates the entry check from
replacement. A miss leaves the entry and its timing wheel event unchanged.

## Storage admission

The engine divides the configured total before starting workers. The owner
checks the condition and [projected charge](MEMORY.md) at one instant.
Pressure permits one wheel batch and one retry. With SIEVE or LRU enabled, if
cleanup finishes below the batch limit, the owner can also plan a bounded
set of victims. GET and EXISTS mark live hits on the same owner. No key
or policy state crosses an await during selection or removal. Local Session and queued
Client calls surface the same OutOfMemory error. Dispatch writes an OOM
reply and continues processing the connection. Queue permits and storage
bytes are independent.

## Expiration

The owner computes relative deadlines at execution. Both Session and Client
use the same Shard methods. A monotonic deadline determines visibility on every
key access. Physical counts can include expired entries until reclamation.
Each worker has one periodic task and a 256-slot timing wheel. Ordered buckets
retain one owned key copy per scheduled deadline. Updates cancel old events.
Long delays need no per-key timer. Each tick processes at most 128 events,
checks deadlines against current entries and skips missed timer bursts.
The timer is cancelled when the worker inbox finishes draining.

## Saturation and shutdown

A full queue suspends admission. One extra channel position is reserved for
Wake. Router::close closes admission and wakes receivers. The worker closes
its inbox and drains admitted storage commands. Dropping a reply receiver
cannot undo an admitted write. Engine::shutdown joins threads on a blocking
task. LocalSet teardown can cancel open handlers before replies reach peers.
Queue capacity limits messages, not total bytes or waiting clients. Storage
uses fixed local budgets. Opt-in SIEVE and LRU can evict live rows. See the [review guide](PRINCIPLES.md).
