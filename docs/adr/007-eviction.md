# ADR-007 — Eviction and memory pressure
Status: Accepted

## Decision
Implement SIEVE, exact LRU within each shard, and noeviction. Keep eviction independent by shard. SIEVE is the candidate initial default, subject to benchmarks; select a policy in configuration. SIEVE tracks whether entries were visited and advances an eviction cursor without moving every accessed item; LRU tracks recency. Share compact internal bookkeeping where sensible, without duplicating key/value allocations.

When capacity is insufficient, reclaim expired entries, then apply the chosen policy until enough bytes can be reclaimed. Reject an oversized or inadmissible write safely; protect the previous value on failed replacement. Bound eviction work per cycle and apply backpressure/admission control rather than unbounded loops.

## Consequences
A per-shard policy is not global LRU. Uneven shard utilization is an accepted initial trade-off. Compare object hit rate, byte hit rate, CPU, memory overhead and tail latency across realistic variable-sized workloads. Do not assume SIEVE wins every workload.
