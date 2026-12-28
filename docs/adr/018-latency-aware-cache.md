# ADR-018 — Latency-Aware Cache, Circuit Breaker & Slow Log
Status: Deferred

## Context and scope

A cache can slow an application down if a saturated shard consumes the
time the application needs to query its source of truth. Evaluate failing
fast on RESP2 `GET` after V0.1. The slow log can observe other commands
without changing their behavior. Extending the read policy to `MGET`,
`EXISTS`, TTL queries or any other command requires a separate decision.

Preserve the [RESP2 subset](002-protocol.md), [shared-nothing Rust workers
with one Tokio current-thread runtime each](003-concurrency.md) and
[worker-owned hashbrown storage](004-storage.md) with `bytes::Bytes`.
Keep local access direct, remote queues bounded and global locks out of
storage. This proposal adds no runtime behavior or configuration today.

## One server deadline per GET

Start a configurable **20 ms** budget when the connection worker decodes
a complete GET, before internal admission. Use one absolute monotonic
deadline through routing, queue and permit waits, both directions of
inter-worker communication, owner execution, reply preparation and time
held for [response batching](../plans/PERF-001-resp2-batching.md). Never
restart the budget at a worker boundary. Enforce authentication and command
validation before applying any fallback.

1. Check for expiry (`now >= deadline`) before admission, at dequeue,
   before execution and before committing the ordered reply to transport.
   Bound waits by the remaining time. Cancel pending admission and skip
   expired queued reads where possible. Release capacity on every exit.
2. A synchronous shard operation can overrun the budget. Discard late
   results and resolve each reply slot exactly once. Preserve sequential
   effects under [ADR-008](008-networking.md). Dropping a reply receiver
   alone cannot cancel queued work. Fence skipped work against later
   commands so a stale GET cannot update recency after a subsequent SET.
3. Flush early as the earliest pending deadline approaches. Keep bounded
   reply slots replaceable until the batch is committed. Substitute the
   fallback in place for an expired GET, preserving every other reply and
   its order. Never rewrite a partially sent batch or send a second reply.
   On transport failure retain the existing connection failure semantics.

The budget ends at handoff for the ordered socket write. Time blocked
behind earlier replies after decoding consumes the budget. Input still
awaiting decoding, delivery over TCP/TLS and client scheduling can add
delay. A stalled event loop can even delay the fallback. Clients need
their own end-to-end timeout and time for fallback. **Delivery within
20 ms is not guaranteed.**

## Fail-fast outcomes

Use one policy for deadline expiry and admission rejection due to overload
or an open circuit. Classify the first terminal cause once per GET.

| Outcome | `error` (proposed default when enabled) | `miss` (explicit administrator opt-in) |
| --- | --- | --- |
| Live value in time | Original bulk string, including empty values | Same |
| Absent or expired in time | RESP2 null bulk string | Same |
| Deadline exceeded | Explicit RESP2 timeout error | `$-1\r\n` (timeout miss) |
| Saturation or circuit rejection | Explicit RESP2 overload error | `$-1\r\n` (overload miss) |

In Cache-Aside, a null reply lets the application query its source
directly. It cannot distinguish a synthetic miss from genuine absence
on the wire. This can amplify backend traffic and trigger a stampede.
Never delete, invalidate or change a key's [TTL](006-expiration.md) because
a read timed out. A completed lookup may already have affected
[eviction metadata](007-eviction.md).

Preserve protocol, AUTH, shutdown and terminal engine errors. Never apply
the fallback to writes, hide a write failure or acknowledge an unknown
outcome. In a `SET / GET / SET` pipeline only the middle reply is eligible
for substitution. Both writes retain their actual outcomes and positions.

## Circuit breaker per shard

Keep independent state per owner worker. Publish bounded local admission
signals to routing workers so they can reject before enqueue even when
the owner stalls. Use no central coordinator on the request path. A full
remote inbox alone need not block a healthy direct lookup.

| State | Admission and transitions |
| --- | --- |
| `CLOSED` | Admit normally. Open on sustained owner-attributable failures or confirmed worker unavailability. |
| `OPEN` | Immediately reject affected GETs without enqueueing. After a monotonic cooldown, allow controlled probes. |
| `HALF_OPEN` | Cap concurrent and total trial GETs per shard across all senders. Reject excess traffic. Reopen on failed recovery and restart cooldown. Close after enough healthy probes below the recovery thresholds. |

Track deadline exceedance rate, sustained queue saturation, processing
latency and worker availability in bounded rolling windows. Require a
minimum sample count for rates and use hysteresis between opening and
recovery thresholds. An on-time genuine miss is a healthy probe.
Exclude breaker rejections from failure samples. Do not penalize a shard
for connection-side batching, slow readers or another shard's delays.
Keep sampled process readiness separate from shard admission.

## Native slow log

Measure command processing with monotonic time through batch handoff.
Count commands taking **at least 5 ms** (configurable), independently of
the GET deadline and whether a record survives export. A slow successful
write retains its normal reply.

- For each qualifying command, keep a fixed-size record in a bounded
  per-worker circular buffer. Include the Unix timestamp in milliseconds,
  normalized command, worker or shard, total processing duration, queue
  wait, execution duration, outcome and degradation reason when available.
  Omit unknown timings. Use fixed vocabularies for names and reasons.
- Follow the [existing JSON event format](009-observability.md). Never
  capture keys, values, stored content, credentials, raw arguments, client
  identifiers or free-form errors, even in memory. Use a fixed fallback
  for unknown commands.
- Rate-limit stdout export per worker. Hand off without waiting to a
  bounded exporter outside the worker loop. Overwrite old entries or drop
  exports on pressure and count losses. No global locks, unbounded queues,
  synchronous disk I/O or logging backpressure on cache operations.
- Defer `SLOWLOG GET`, `SLOWLOG LEN` and `SLOWLOG RESET`. Require a separate
  [administrative authorization review](010-security.md) before exposing
  them. Ordinary connection authentication grants no administrative role.

## Metrics and interpretation

Use [worker-local counters and periodic Prometheus snapshots](009-observability.md).
Limit dimensions to configured workers or shards and fixed command,
state, outcome and reason sets. Never label by key, client or content.

| Signal | Interpretation |
| --- | --- |
| Owner hits and legitimate misses | Preserve [existing lookup counters](../architecture/MAP.md#observability). A rejected read performs no lookup. A late actual lookup can still count here. |
| GET reply outcomes | Count hits, legitimate misses, timeout misses, overload misses and explicit errors separately at the connection. Never add synthetic misses to owner misses. |
| Deadline breaches and rejected requests | Count expired GETs in either mode and rejections by reason, including saturation and breaker state. These diagnostics can overlap reply outcomes. |
| Breaker | Current state gauge per shard and transition counters by state pair. |
| Slow commands and discarded records | Count threshold crossings independently from ring overwrites, rate-limited exports and exporter drops. |

Keep the existing dispatch histogram intact. Measure queue time, owner
execution, batching delay and total server time separately. Measure
round-trip latency at the client. Report failures and timeouts alongside
latencies so incomplete requests stay visible.

## Conceptual configuration

This example explicitly enables a Cache-Aside profile. The sections and
names are illustrative and unsupported by today's flat configuration.

```toml
[latency]
read_timeout_ms = 20
on_read_timeout = "miss"

[slowlog]
enabled = true
threshold_ms = 5
max_entries = 1024
export_stdout = true

[circuit_breaker]
enabled = true
scope = "shard"
```

Preserve current behavior by default while evaluating these features.
Prefer `error` when fail-fast reads are enabled without an explicit policy.
Keep per-command recording and export opt-in under ADR-009. Apply
[ADR-005](005-autotuning.md) at startup to budget rings (1,024 entries
per worker in this example), export buffers, windows and pending reply
metadata within effective memory limits. Validate bounds and reject
unsafe overrides. Keep disabled features inexpensive.

## Future Gateway integration

Under [ADR-017](017-gateway.md), evaluate per-backend deadlines within
the remaining request budget, per-node breakers, degraded shard detection,
load shedding and gradual traffic recovery. Share remaining durations
across hosts, never process-local clock instants. Evaluate a local
microcache and bounded request coalescing against stampedes. Prefer
explicit backend errors so synthetic misses cannot seed negative cache
entries. Respect ownership and write safety. No Gateway hooks are required.

## Trade-offs and evidence required

Earlier flushes can reduce batching efficiency. Deadline checks and
instrumentation consume CPU and memory. Aggressive thresholds can shed
healthy hits, while slow recovery can keep a repaired shard idle.

- Test exact deadline boundaries, saturated admission, late owner replies,
  mixed pipelines, partial writes, AUTH failures and unchanged TTLs.
  Exercise cooldown, concurrent probes, healthy misses, a stalled shard
  beside a healthy shard and blocked stdout with bounded memory.
- Follow [ADR-011](011-testing.md) on controlled Linux with matched
  resources, datasets and offered load. Compare the unchanged baseline,
  deadline checks alone, instrumentation with and without export, and
  each breaker and fallback mode. Include local and remote traffic,
  varying pipeline depths, saturation, isolated failure and recovery.
- Report P50, P95, P99 and P99.9 by outcome for server and client,
  throughput, useful hits per second, hit rate, CPU, RSS, rejections,
  synthetic misses and extra backend requests and latency. Compare
  end-to-end application time including fallback. Lower cache latency
  obtained solely by returning more misses is not an improvement.

## Open decisions

Which thresholds, window sizes, cooldowns and probe limits work across
resource budgets? How should senders share a bounded probe allowance and
detect stale owner signals? What is the cost of retaining replaceable
batch slots versus flushing earlier? Validate error wording with clients
and decide configuration syntax, export limits and acceptable backend
load before adoption.
