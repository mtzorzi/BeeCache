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
  entry_metadata_bytes = N × size_of::<(Box<[u8]>, Entry)>(). This includes
  the key handle, Bytes handle, optional deadline and padding **inside M**.
  M minus this subtotal represents the remaining table overhead.
- S = size_of::<Shard>(), including inline counters, map and wheel headers.
  W = slots.capacity() × size_of::<Bucket>() for the vector backing store.
- E counts scheduled events. T = E × size_of::<(Instant, Box<[u8]>)>().
  C sums lengths of their independent boxed key copies.
- estimated_overhead_bytes = S + M + W + T + C.
  accounted_bytes = P + estimated_overhead_bytes. Never add the metadata
  subtotal again. A fresh shard costs S + W. Deleting its last key can leave
  M allocated.

## Ownership and limits

An arbitrary Bytes slice can pin a much larger owner. Accepted writes copy
the visible bytes into fresh compact storage after checking options and
conditions. This costs O(value length) even for already compact input and
can briefly keep both buffers alive. Keys are boxed on insertion. Replacing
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

## Fixed budgets and noeviction

[Task 011](../plans/011-memory-budgets.md) sets a temporary 64 MiB total
for a small local instance. This avoids guessing host capacity. Override
BEECACHE_STORAGE_BYTES or call Engine::start_with_budget(workers, queue,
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
   value and its event if present. For an absent row add the new key length.
   Add the new value and, for a deadline, one event tuple and key copy.
   EXPIRE and PERSIST retain the value. Equality with the budget fits.
3. A vacant insertion with no guaranteed spare capacity may need growth.
   Check the lower bound of one row per entry before reserving. Use
   try_reserve on an empty candidate for N + 1 rows, with the same hasher.
   Substitute its measured allocation for M. Remember one rejected layout
   by requested count so repeated insufficient offers skip reservation.
   Recheck actual allocation on acceptance. Reservation failure leaves
   the original map intact. No key or value copies precede admission.
4. On pressure process at most 128 wheel events, including due deadlines
   in the unfinished tick without skipping future deadlines. Reproject once
   if events were processed. Expired rows may remain after OOM. More writes
   can succeed after a later tick or DEL. No scan selects victims.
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
