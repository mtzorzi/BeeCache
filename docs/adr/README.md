# Architecture decision records

Decision status records design approval. See the [architecture map](../architecture/MAP.md) for implemented behavior. Details called out as candidates/open questions are not silently approved.

## Approved revisions

The initial accepted texts are version v1 at
[1ebea54](https://github.com/mtzorzi/BeeCache/commit/1ebea54d18825797bf60e95697f1eaf521dc94f2).
Track each accepted ADR in Git. On an approved revision, increment its
version here and preserve the earlier text in Git history. For a replacement
decision, link the superseding ADR. Deferred records have no approved version.

| ADR | Decision | Status | Approved version |
| --- | --- | --- | --- |
| [000](000-open-source.md) | Open source and licensing | Accepted | v1 |
| [001](001-scope.md) | Vision and scope | Accepted | v1 |
| [002](002-protocol.md) | Binary key-value and RESP | Accepted | v1 |
| [003](003-concurrency.md) | Rust, Tokio and shared-nothing | Accepted | v1 |
| [004](004-storage.md) | Storage engine | Accepted | v1 |
| [005](005-autotuning.md) | Resources, memory and connection autotuning | Accepted | v2 |
| [006](006-expiration.md) | Expiration and TTL | Accepted | v1 |
| [007](007-eviction.md) | Eviction | Accepted | v1 |
| [008](008-networking.md) | Networking and communication between shards | Accepted | v1 |
| [009](009-observability.md) | Observability | Accepted | v1 |
| [010](010-security.md) | Security | Accepted | v2 |
| [011](011-testing.md) | Tests and benchmarks | Accepted | v1 |
| [012](012-hybrid-storage.md) | Hybrid storage and optional persistence | Deferred | — |
| [013](013-availability.md) | Active-Active Replication & High Availability | Deferred | — |
| [014](014-release-engineering.md) | Release Engineering & OCI Distribution | Accepted | v1 |
| [015](015-kubernetes.md) | Kubernetes Deployment & Helm Distribution | Accepted | v3 |
| [016](016-memory-compression.md) | Adaptive Memory Compression | Deferred | — |
| [017](017-gateway.md) | BeeCache Gateway: Intelligent Routing & Multi-Level Caching | Deferred | — |
| [018](018-latency-aware-cache.md) | Latency-Aware Cache, Circuit Breaker & Slow Log | Deferred | — |
