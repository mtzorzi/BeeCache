# Roadmap

The order below is a proposed implementation sequence for approved architecture, not a promise of dates. Each milestone must be independently reviewable.

## M0 — Project foundation

- [ ] Review and approve the foundation documentation.
- [ ] Confirm repository name, license notices, WSL2 tooling and local GitHub authentication.
- [ ] Create and review the initial documentation commit.
- [ ] Establish minimal CI and dependency license policy as the Rust workspace is introduced.

## M1 — First end-to-end vertical slice

- [ ] Learn Cargo, Rust ownership, error handling and tests.
- [ ] Establish a small Rust workspace and a server binary.
- [ ] Worker-owned shards, one Tokio current-thread runtime per worker.
- [ ] TCP connection handling, bounded inter-worker routing, local fast path.
- [ ] Incremental binary-safe RESP2 parser and encoder.
- [ ] PING, GET, SET, DEL and EXISTS; test client-visible behavior.
- [ ] Measure the initial implementation with one and multiple workers.

## M2 — Cache semantics and capacity

- [ ] SET expiration and conditional options; EXPIRE, TTL, PTTL, PERSIST.
- [ ] Lazy expiration plus per-shard timing wheel.
- [ ] Memory accounting, per-shard budgets, SIEVE, exact per-shard LRU and noeviction.
- [ ] Pipelining; multi-key commands only after cross-shard semantics are specified and tested.
- [ ] Resource-aware startup and connection admission with bounded buffers and queues.

## M3 — Operational V0.1

- [ ] Prometheus metrics, structured logs, health and readiness endpoints.
- [ ] Password authentication and optional native TLS.
- [ ] Parser fuzzing, integration tests and CI gates.
- [ ] Test container execution, Linux cgroups and Kubernetes resource detection.
- [ ] Reproducible benchmarks and release documentation.
- [ ] Publish V0.1 only after the above acceptance checks, with GPL source and notices.

## Future (not part of V0.1)

- Hybrid memory/SSD storage and optional crash-recoverable durability.
- Replication and high availability.
- More protocol capabilities only when justified by real cache use cases.
- Advanced I/O, memory layout, admission and dynamic tuning only with evidence.
