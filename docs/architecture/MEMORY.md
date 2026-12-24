# Physical storage accounting

Call Shard::memory_usage on the owner. Both local and routed writes reach
the same [storage boundary](../../src/storage.rs). A snapshot copies scala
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
an expired row while reporting absence. Rejected conditional SET preserves it.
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
nor an upper bound for future admission. See [the plan](../plans/010-memory-accounting.md).
