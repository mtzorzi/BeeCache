# Physical storage accounting

Call Shard::memory_usage on the owner. Both local and routed writes reach
the same [storage boundary](../../src/storage.rs). A snapshot copies scalar
fields in constant time. No scans, allocations, locks or cross-worker totals
are required. The [test oracle](../../src/storage/accounting.rs) alone walks
the table and wheel to recompute byte counts.

## Formula

All sizes use the current target layout in bytes. Counts are physical.

- N = entries.len(). K and V sum key and value lengths across those N entries.
  Payload P = K + V. Empty keys and values still occupy a table row.
- M = hashbrown allocation_size(), the requested table layout including spare
  buckets, alignment and control bytes. map_capacity is the reported usable
  entry capacity, which may change with tombstones. It is a count.
  entry_metadata_bytes = N × size_of::<(Arc<[u8]>, Entry)>(). This includes
  the key handle, Bytes handle, optional deadline, sequence, visited flag and padding **inside M**.
  M minus this subtotal represents the remaining table overhead.
- S = size_of::<Shard>(), including inline counters, map and wheel headers.
  W = slots.capacity() × size_of::<Bucket>() for the vector backing store.
- E counts scheduled events. T = E × size_of::<(Instant, Box<[u8]>)>().
  C sums lengths of their independent boxed key copies.
- H = key_header_bytes estimates two usize counters per Arc allocation
  for all policies. I = eviction_index_bytes charges one (u64, Arc<[u8]>)
  tuple per SIEVE row, allocated node capacity for LRU and zero with noeviction. The index shares the key
  allocation. The map and index do not each charge the same key bytes.
- estimated_overhead_bytes = S + M + W + T + C + H + I.
  accounted_bytes = P + estimated_overhead_bytes. Never add the metadata
  subtotal again. A fresh shard costs S + W. Deleting its last key can leave
  M and LRU slots allocated.

## Ownership and limits

An arbitrary Bytes slice can pin a much larger owner. Accepted writes copy
the visible bytes into fresh compact storage after checking options and
conditions. This costs O(value length) even for already compact input and
can briefly keep both buffers alive. Keys use compact Arc slices on insertion. Replacing
a value keeps its key. The counters themselves add O(1) checked arithmetic
per changed row or event. Impossible overflow or underflow panics in all
profiles to expose an invariant violation. Reads leave counters alone.

Expiry hides a row immediately. Removal charges are released only on physical
delete, replacement or matching active cleanup. DEL can physically remove
an expired row while reporting absence. A failed NX or XX condition preserves it.
The wheel charges successful inserts and releases successful cancels or pops
once, even when a popped deadline no longer matches. Renewal replaces an
event and PERSIST cancels it. The existing temporary cancellation key is
outside the snapshot.

This model omits private B-tree node links, unused node slots and retained
empty nodes, Bytes sharing control blocks, allocator headers, rounding,
fragmentation and transient allocations. GET clones may outlive deletion.
The charge ends when the shard drops ownership. Runtime, Rc/RefCell wrappers,
stacks, network buffers and queues are outside the model. Resident pages can
be shared, uncommitted or retained by the allocator. The total is neither RSS
nor an upper bound on process memory. See [the plan](../plans/010-memory-accounting.md).

## Startup resources

[Task 015](../plans/015-resource-aware-startup.md) sizes the server once.
On Linux, match /proc/self/cgroup with mountinfo and walk visible ancestors.
Use the smallest CPU allowance from available parallelism, task affinity,
cpuset and quota divided by period (round down, minimum one). Use the
minimum of MemAvailable, physical memory and each finite memory ceiling
minus its current usage, saturating at zero. A finite ceiling with missing
usage leaves no assumed headroom. Hidden ancestors cannot be measured.
Recognized containers without a corresponding limit or hint use at most
two CPUs and 256 MiB. Missing host memory data also defaults to 256 MiB.

The target is 75% by default. Reserve 8 MiB for the runtime and 3 MiB
per worker including queue metadata. Cap workers at 64, normally one per
12 MiB of target or fewer. Keep 32 descriptors plus six per worker after
subtracting open files from the soft limit. Reserve 4 MiB per active
session for request, response, retained values and overhead. Auto sessions
use up to a quarter of the remaining pool, at least one if feasible, capped
by descriptors, storage needs and 1024. Remaining bytes fund storage.
These are initial estimates. Temporary tables, allocators, stacks and kernel
buffers can change peak memory. Benchmark before production sizing.

Auto queues use twice the rounded-up sessions per worker, capped at 256.
Read buffers grow from 1 KiB to 2, 4 or 8 KiB at target thresholds of
128 and 512 MiB. TCP_NODELAY is enabled. The requested backlog follows
the session ceiling up to 1024 and the OS applies its own cap.
A permit is acquired before accept. Slow writers suspend their own handler.
Within the session estimate, each connection has three independent buffers.
The read vector starts at 1 KiB. The lazy pipeline batch can retain up to
8 KiB. The lazy single-reply encoder gets the same automatic ceiling
as the read vector (2, 4 or 8 KiB). Its actual capacity follows replies
independently of the read window. The effective retention ceiling is the
smaller of that budget and the optional positive
[operator limit](../../README.md#reply-buffer-retention). The server drops
larger allocations after copying to a batch or completing a direct write,
before reading again. After encoding a variable-width bulk header, the
encoder reserves the payload and the final delimiter together. Replies
of 8 KiB or more still bypass the batch. See [PERF-002](../plans/PERF-002-buffer-reuse.md).

At the largest automatic setting these buffers retain at most 24 KiB per
connection, or 24 MiB across 1024 sessions. This excludes partial decoder
state, in-flight replies, allocator overhead, socket queues and TLS.
A slow write can keep an exceptional allocation live until completion,
failure or cancellation. Clearing resets length without erasing memory.
Dropping a buffer need not return resident pages to the OS.

A blocking-pool task samples available headroom once per second. Below
one sixteenth of startup headroom (threshold capped at 32 MiB), the binary
returns OOM for SET, MSET and positive EXPIRE before storage dispatch.
Reads, DEL, PERSIST and immediate expiration remain available. Admission
resumes at twice the threshold. Workers, routing and shard budgets stay
fixed. The monitor does not cancel admitted commands or force eviction.

## Fixed budgets and admission

[Task 011](../plans/011-memory-budgets.md) retains the 64 MiB default
for Rust constructors. Override the server storage allocation with
`BEECACHE_STORAGE_BYTES` using the [size syntax](../../README.md#storage-budget).
The [binary](../../src/main.rs) converts the total to bytes once at startup,
before dividing the budget. A bare integer remains a byte count. For example,
`1G` is 1,073,741,824 bytes in total, or 512 MiB per worker with two workers.
The Rust API still takes bytes in Engine::start_with_budget(workers, queue,
tick, total). With p workers, owner i gets floor(total / p) plus one byte
when i < total % p. The smallest share must cover S + W (the empty
shard and slot allocation above). No borrowing or redistribution occurs.
Standalone Shard::new uses the full default. Shard::with_budget accepts
a single share. The inline budget and cached layout are included in S.

The budget is a ceiling on committed accounted_bytes at command boundaries.
RSS measures resident process pages across all workers. Allow separate
headroom for the omitted costs above, including both tables during growth.
No operating system allocation guarantee follows from successful admission.

### Projection at one monotonic instant

1. Validate arguments and deadline, then check logical existence. A failed
   NX/XX returns false without cleanup or allocation by storage.
2. Start with accounted_bytes. For a physical replacement subtract the old
   value and its event if present. For an absent row add the new key length, header and applicable index cost.
   Add the new value and, for a deadline, one event tuple and key copy.
   EXPIRE and PERSIST retain the value. Equality with the budget fits.
3. A vacant insertion with no guaranteed spare capacity may need growth.
   Check the lower bound of one row per entry before reserving. Use
   try_reserve on an empty candidate for N + 1 rows plus applicable eviction headroom, with the same hasher.
   Substitute its measured allocation for M. Remember one rejected layout
   by requested count so repeated insufficient offers skip reservation.
   Recheck actual allocation on acceptance. Reservation failure leaves
   the original map intact. No key or value copies precede admission.
4. On pressure process at most 128 wheel events, including due deadlines
   in the unfinished tick without skipping future deadlines. Reproject once
   if events were processed. Expired rows may remain after OOM. More writes
   can succeed after a later tick or DEL. SIEVE and LRU can continue to victim selection.
5. Transfer rows only after successful admission. Growth rehashes existing
   rows in linear time and transiently holds both tables. Routine projections
   use constant-time counters and expected constant-time map lookups plus
   key hashing. Debug assertions compare projection with committed usage.

Shard::set and Shard::set_with_options now return Result with WriteError.
Arithmetic overflow and failed capacity reservations surface as OutOfMemory.
InvalidExpiration and condition misses remain distinct. RESP2 OOM leaves
live values and deadlines intact. PERSIST, DEL, reads and smaller writes
remain usable. Allocation failures inside infallible Rust operations such
as copying Bytes or growing B-tree nodes can still terminate the process.

## Batch admission

MSET reduces at most seven pairs to distinct targets in last-occurrence
order. Admission projects each row delta against the same table and
checks the final allocation, including SIEVE IDs and LRU slots. Retry
after at most one wheel batch. A single bounded victim plan protects
all targets and covers both the slot and byte deficits. Reserve any
fallback table before deleting victims. A failed plan can reclaim expired
rows or advance the SIEVE hand, but preserves live rows and deadlines.
Installation can temporarily hold old and new payloads during replacement.

MGET checks the sum of live lengths including duplicates before promoting
or cloning hits. The 1 MiB payload cap excludes RESP framing (at most 15
bulk headers and trailers plus the array header). Shared Bytes and the
encoded reply can coexist outside the storage budget during dispatch.
A slow writer delays further dispatch on that connection.

## Exact LRU under pressure

[Task 013](../plans/013-exact-lru.md) maintains a doubly linked list in
a dense vector. Each allocated slot costs one Arc slice handle and two
usize links, even when empty. Growth preflights both allocations and
moves nodes in linear time. Old and new buffers can coexist temporarily.
Deletion repairs the moved last node and retains capacity for reuse.
Small values can therefore reach the budget sooner than expected.

Live GET and EXISTS hits and successful SET promote in constant time
after lookup. Metadata operations leave order intact. The owner scans
at most 128 positions from oldest to newest, skipping the write target.
Insufficient reclaimable bytes cause OOM before any live removal.
LRU uses the default 12.5% table headroom with the same small-table
exception as SIEVE. The SIEVE setting has no effect on LRU.

The owner borrows recency through RefCell only during synchronous work.
Shard remains Send but loses Sync for all policies. Rust callers sharing
a shard across threads should route requests through Engine clients.

## SIEVE under pressure

[Task 012](../plans/012-sieve-eviction.md) uses a per-shard B-tree ordered
by increasing insertion ID. IDs survive table rehashes. A deleted ID leaves
no index record. Deleting the hand target resumes at the next ID or wraps.
A live SET keeps its position and marks a hit. An expired replacement gets
a fresh unvisited ID. GET and EXISTS set the visited flag only for a live
hit. TTL inspection and deadline changes leave policy order alone. Relaxed
atomic access preserves shared reads of Shard. Only the exclusive owner
consumes a hit. Sequence exhaustion rejects new insertions without wrapping.

When projection fails after cleanup, stop with OOM if the wheel consumed
all 128 events and more work might remain. Otherwise scan at most 128
candidates, starting at the hand. Skip the write target. Clear visited flags
and plan cold victims in order. Only after one revolution can the scan
reconsider the skipped hits within the remaining allowance. Charge each
victim once, including its event. A failed scan may advance the hand and
age visited flags. It cannot remove live rows. A later attempt can succeed
after aging. A write requiring more than one batch of victims can still fail.

SIEVE reads BEECACHE_SIEVE_RESERVE_PERCENT once at startup. The default
is 12.5% of fresh usable capacity. Represent the percentage as an integer
p in thousandths of a percentage point, with 0 <= p < 100000. For capacity
C reserve floor(C × p / 100000) slots, capped to leave the first 127
positions available when present. The cap avoids a drop in usable capacity
at the small-table boundary for high settings. For a target of N >= 128
rows, request floor((N - 1) × 100000 / (100000 - p)) + 1 slots. Use the
same rule for growth and tombstone recovery. Reject unrepresentable sizes.
At C = 224 the default leaves 196 slots and 6.25% leaves 210.

This is a slot limit inside M,
not another byte charge. Reaching it requests a larger layout. If that
layout exceeds the budget, replace existing rows even if the raw payload
would fit. This trades entry density for fewer full-table rebuilds.
Tombstones can still exhaust physical capacity. In that case preflight a
fallback table before deleting any victim and transfer surviving rows only
if deletion does not restore a usable slot. This can require linear time
and temporary memory proportional to the table. The scan bound covers
policy work, not a hard latency or RSS limit. Index insertions and removals
cost O(log N). Temporary scan vectors hold at most a batch of candidates
each. Private B-tree allocation overhead remains outside the model.
