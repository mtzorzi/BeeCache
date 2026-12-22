# ADR-001 — Vision and scope
Status: Accepted

## Decision
Build a cache-first, high-performance binary key-value server. Target simple operation, low latency, multicore scalability, and memory efficiency, with web/API acceleration (including HTML and arbitrary binary values) among its use cases. Clients own serialization and HTTP semantics; BeeCache is not an HTTP reverse proxy.

V0.1 is standalone and memory-only. Data is ephemeral in this mode. Design boundaries so hybrid RAM/SSD and optional persistence can be added later without rewriting the protocol or engine. Replication and clustering are deferred.

## Consequences
Do not implement a general-purpose database, secondary indexes, specialized data structures or scripting. No performance claims without measurements. Learning is an explicit project objective.
