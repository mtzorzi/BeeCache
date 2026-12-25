# ADR-016 — Adaptive Memory Compression
Status: Deferred

## Context

More values might fit in a fixed shard budget if their contents compress
well. A cache hit could then require CPU and a full-size output buffer.
Concurrent reads of one popular value could exhaust memory even when the
stored representation is tiny. Evaluate this trade-off after V0.1. This
record changes no storage layout, configuration or dependency.

## Observable behavior

Under [ADR-004](004-storage.md), study lossless compression of individual
values only. Leave keys unchanged. Allow raw and compressed entries in the
same shard. Identify the representation, codec and original byte length.
Return the exact original bytes through [RESP2](002-protocol.md), including
empty values and embedded binary delimiters. Require no client changes.

Keep conditional writes atomic on the owner. Check logical size before
compression regardless of expected savings. A failed NX or XX must skip
codec work and preserve the entry. A representation change alone must
preserve [expiration](006-expiration.md) and [eviction](007-eviction.md)
state. Background work must never count as a client hit or revive an
expired, removed or replaced value.

## Candidates and selection

Compare uncompressed storage with LZ4 (evaluate Rust's lz4_flex first),
Zstandard Fast and low Zstandard compression levels. Select no library
until benchmarks and a review of safety, sources, licenses and transitive
dependencies under [ADR-000](000-open-source.md) establish suitability
for GPL-3.0-only. Use safe Rust. Any new unsafe code requires prior approval.

Provisional modes are `off` (raw), `lz4` (selective LZ4), `zstd-fast`
(selective Zstandard Fast) and `auto` (adaptive selection). Keep compression
off by default until reproducible performance and safety evidence supports
a separate decision. Names and parameters remain open.

- Test configurable minimum and maximum eligible logical lengths. Start
  experiments with a 1 KiB minimum and 20% minimum net savings. Both are
  benchmark hypotheses only.
- Compare equivalent retained costs. Divide the difference between raw
  and encoded costs by the raw cost, including representation metadata
  and retained capacity on each side. Skip empty values. Measure any
  increase in table layout across all buckets, including raw entries.
- Skip encoding when CPU, workspace or work limits would be exceeded.
  If compression fails or savings fall short, try raw storage through
  normal admission. Commit only a fully prepared, admitted replacement.
  If neither fits, preserve the previous live value and deadline.

## Scheduling and adaptation

Preserve [shared-nothing ownership](003-concurrency.md) and one Tokio
current-thread runtime per worker. Compare two strategies independently.

| Strategy | Cost and safeguard |
| --- | --- |
| Encode on insertion | Adds write latency. Cap input, output, CPU time and work per operation. Skip work that cannot fit a bounded worker time slice. |
| Encode cold values in the background | Requires temporary headroom and may race writes. Bound candidate scans, queue bytes, concurrency and work per cycle. Discard stale results after the owner rechecks identity, version, expiry and admission. |

A timeout cannot interrupt a synchronous codec call on a worker. Evaluate
bounded offloading for expensive work, including decoding. Keep mutation
on the owner, preserve command order and avoid global locks. Apply
backpressure on saturation and release reservations on cancellation.

Study per-worker adaptation under [ADR-005](005-autotuning.md). Sample CPU
utilization, memory pressure, effective memory budget, access frequency,
observed compressibility and encode/decode latency. Favor cold, compressible
values when memory is scarce and CPU is available. Back off under CPU or
tail-latency pressure. Bound sampling costs and test for oscillation.

## Accounting and safe reads

Extend the [physical accounting model](../architecture/MEMORY.md) only
after a separate design review. Keep these quantities distinct.

| Quantity | Budget treatment |
| --- | --- |
| Original logical length | Enforce request and decoded value limits independently of stored size. |
| Stored bytes and metadata | Charge raw or compressed bytes to the owning shard. Count inline metadata through the table layout once and charge separate allocations explicitly. |
| Codec workspace and temporary buffers | Reserve space before work for scratch memory, input retained during replacement, candidate output and temporary decompression buffers. |
| Outstanding responses | Retain the charge until the last consumer releases the buffer, even after deletion. Transfer the reservation when reusing decoded output for a reply. |
| Effective allocated memory | Measure allocation capacity, allocator overhead and fragmentation alongside accounted bytes and process RSS. |

Give each worker bounded transient allowances within the process budget.
Reserve across concurrent reads and queued replies before allocating.
A per-value cap alone cannot bound a pipeline of large GETs. Pause admission
or fail safely when capacity is unavailable. Never borrow another shard's
storage budget or assume eviction immediately frees outstanding buffers.

Follow [ADR-010](010-security.md). Initially use no dictionaries shared
between values. Validate codec identifiers, lengths and checked arithmetic
before allocation. Bound expansion, decoder workspace, bytes produced and
work even for malformed input. Require exact decoded length and successful
completion before returning bytes. Reject detected corruption without
partial output or disclosure of payloads. Evaluate integrity checks for
corruption that preserves length.

## Evidence required before adoption

Follow [ADR-011](011-testing.md) on controlled Linux hardware. Replay the
same key traces with fixed memory and CPU limits, worker counts, TTLs and
eviction policies for raw storage and each candidate. Include small and
large JSON, HTML, plain text, random binary and already compressed values.
Exercise read-heavy, write-heavy and mixed workloads, hot keys and slow
pipelined readers. Repeat runs and publish inputs, versions and settings.

Measure throughput, P50/P95/P99 latency, CPU per operation, RSS, accounted
bytes, logical-to-stored compression ratio and net savings. Compare object
and byte hit rates under the same memory limit, eviction counts and bytes
evicted. Capture peak memory during both encoding and decoding. Include
the cost of disabled compression against the original baseline.

Test binary round trips, threshold boundaries, corrupt and truncated
inputs, excessive expansion, concurrent decode saturation, failed overwrite,
stale background results and cancellation. Verify bounded memory, released
reservations, unchanged conditional results and TTL behavior.

Revisit [hybrid RAM/SSD storage and persistence](012-hybrid-storage.md)
and [replication and distributed sharding](013-availability.md) separately.
Evaluate migration between nodes with different codec support and the cost
of re-encoding during tier changes. This record defines no disk, replication
or partition transfer format.
