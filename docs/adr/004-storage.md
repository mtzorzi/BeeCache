# ADR-004 — Storage engine
Status: Accepted

## Decision
Each shard owns its own hashbrown::HashMap. The initial conceptual layout is Box<[u8]> for keys and bytes::Bytes for values, with per-entry expiration metadata (initially Option<Instant>). Metadata for expiration and eviction will evolve together.

## Consequences
Use borrowed key lookups and minimize copies or allocations where justified. Ensure small keys/values do not retain arbitrarily large receive buffers. Count actual ownership and allocation overhead, not only payload bytes. Evaluate reuse of routing hashes, hash functions and data layout with benchmarks; preserve resistance to hostile keys. Do not write a custom hash table prematurely.
