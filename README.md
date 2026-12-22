# BeeCache 🐝

**Fast. Efficient. Open.**

> I dedicate BeeCache to my son Bernardo, with love.

BeeCache is an independent open-source engineering project to build a high-performance, self-tuning, binary-safe key-value cache in Rust.

## Vision

- Cache-first: a focused key-value server, not a general-purpose database.
- Shared-nothing: dedicated workers own independent storage shards.
- Standards-oriented: support a documented subset of RESP2 and validate compatibility with existing clients.
- Resource-aware: adapt CPU, memory and connections to the execution environment.
- Efficient: benchmark throughput, latency, memory and cache effectiveness.
- Fully open source: GPL-3.0-only, with no proprietary runtime dependency or paid feature tier.
- Simple operations: built-in Prometheus metrics, structured logs, and sensible defaults.

BeeCache is **pre-implementation**. This repository foundation describes intended capabilities, not features already delivered or measured. The initial release is memory-only; hybrid RAM/SSD storage, optional durability and high availability are future work.

## Documentation

- [Roadmap](ROADMAP.md)
- [Architecture decisions](docs/adr/README.md)
- [Prior art and references](docs/research/PRIOR_ART.md)
- [First development task](docs/development/BOOTSTRAP.md)

## License

BeeCache is licensed under the GNU General Public License, version 3 only (SPDX: `GPL-3.0-only`). See [LICENSE](LICENSE).
