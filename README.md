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

## Current implementation

The in-memory server handles RESP2 PING, SET, GET, DEL and EXISTS. DEL and EXISTS
accept one key each. The server binds to loopback and has no authentication,
expiration, persistence or storage memory budget. Use synthetic data for local development.

Run `cargo run --locked --release` and try `redis-cli -2 PING` in another
terminal. Stop with Ctrl+C. The default port is 6379. Set `BEECACHE_PORT=0`
to let the OS choose a free port and read it from the startup line.

Task 007 and the Engineering Harness subtasks 007.1–007.3 are complete.
Next on the [roadmap](ROADMAP.md) is **Task 008 — TTL & Expiration**
under [ADR-006](docs/adr/006-expiration.md).

## Development commands

- `./scripts/context.sh` summarizes local changes and open milestones.
- `./scripts/check.sh` runs the quality gates and a real server smoke test.
- `python3 scripts/harness.py bench` checks the local measurement workflow.

See the [engineering harness](docs/development/HARNESS.md) for prerequisites,
task handoff, isolation, report fields and measurement limits.

## Documentation

- [Execution plan example](docs/plans/007.3-agent-harness.md)
- [Architecture map](docs/architecture/MAP.md)
- [Golden principles](docs/architecture/PRINCIPLES.md)
- [Agent evaluations](docs/evaluations/README.md)
- [Roadmap](ROADMAP.md)
- [Architecture decisions](docs/adr/README.md)
- [Prior art and references](docs/research/PRIOR_ART.md)
- [First development task](docs/development/BOOTSTRAP.md)

## License

BeeCache is licensed under the GNU General Public License, version 3 only (SPDX: `GPL-3.0-only`). See [LICENSE](LICENSE).
