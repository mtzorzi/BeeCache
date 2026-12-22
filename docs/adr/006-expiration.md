# ADR-006 — Expiration and TTL
Status: Accepted

## Decision
Combine lazy expiration and an active timing wheel per shard. Any operation reading a key must treat an expired entry as absent even if physical reclamation is delayed. The worker advances its wheel and removes expired entries in bounded batches. Do not create one asynchronous timer per key or run a global expiration scan.

Use a monotonic clock in memory-only mode. Time resolution is configurable; choose a default by measurement. Ensure stale timer events cannot delete a replaced or extended key; handle cancellation, overwrite and TTL updates without unbounded metadata growth. A hierarchical wheel is a future candidate for wide TTL ranges.

## Consequences
Logical expiration accuracy and physical memory reclamation are distinct. Test simultaneous expirations, deadline boundaries, immediate expiration, overwrite, removal and clock behavior. Persistent TTL recovery needs a separate design.
