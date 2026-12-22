# Prior art and independent implementation

Initial survey (December 2026) — based on project documentation, not independently reproduced performance or a comprehensive novelty/trademark determination.

| Reference | Relevant ideas |
| --- | --- |
| [Crucible](https://github.com/brayniac/crucible) | Rust, multicore cache, RESP/Memcache, eviction, storage tiering, Linux io_uring. MIT/Apache-2.0. |
| [IronCache](https://github.com/ELares/IronCache) | Rust thread-per-core, broader RESP compatibility, persistence and clustering. MIT/Apache-2.0. |
| [Redistill](https://github.com/redistill-io/redistill) | Rust/Tokio cache using concurrent DashMap. MIT. |
| [Pelikan](https://github.com/twitter/pelikan) | Modular cache services and TTL-aware storage, Apache-2.0. |
| [Foyer](https://github.com/foyer-rs/foyer) | Rust hybrid memory/disk cache library, Apache-2.0. |
| [Memcached Extstore](https://docs.memcached.org/features/flashstorage/) | RAM index with external values on flash; useful precedent for storage tiering. |
| [Valkey](https://github.com/valkey-io/valkey) | Open-source RESP-compatible baseline, BSD-3-Clause. |
| [Dragonfly](https://github.com/dragonflydb/dragonfly) | Multicore cache/datastore and automatic memory sizing; current source-available license is not an approved BeeCache dependency. Use public documentation and benchmark only where permitted. |

## Primary technical references

- [RESP protocol specification](https://redis.io/docs/latest/develop/reference/protocol-spec/)
- [SIEVE eviction research](https://sieve-cache.com/)
- [Tokio runtime](https://docs.rs/tokio/latest/tokio/runtime/)
- [hashbrown](https://docs.rs/hashbrown/)
- [bytes](https://docs.rs/bytes/)
- [Linux cgroup v2](https://docs.kernel.org/admin-guide/cgroup-v2.html)
- [Kubernetes resource management](https://kubernetes.io/docs/concepts/configuration/manage-resources-containers/)
- [Kubernetes Downward API](https://kubernetes.io/docs/concepts/workloads/pods/downward-api/)

## Positioning
BeeCache concentrates on binary key-value caching, shared-nothing ownership, operational simplicity, resource-aware CPU/memory/connection tuning, SIEVE/LRU, a fully open GPLv3 codebase and reproducible experiments. Individual features already exist elsewhere; this is an independent learning and engineering effort, not a claim of invention or superiority.

No competitor source code is incorporated by this foundation. Reassess the license of any specific dependency/version before use, acknowledge legitimate prior art, and avoid copying implementations. Preliminary name research identified unrelated software using BeeCache; no equivalent server was identified in those searches. This is not a trademark or registry clearance.
