# ADR-011 — Tests and benchmarks
Status: Accepted

## Decision
Build verification with cargo fmt, clippy, test and release build; integrate cargo-deny license checking, integration tests, parser fuzzing (cargo-fuzz) and Criterion microbenchmarks as the relevant code appears. Keep the GitHub Actions workflow minimal, with standard public runners; support the same checks locally.

Run reproducible comparative benchmarks using redis-benchmark/memtier_benchmark and equivalent resource budgets, command semantics, TLS, persistence, datasets and workload settings. Compare against Valkey, Redis, Dragonfly where license permits, and relevant Rust caches. Never claim a benchmark result that was not run.

## Workloads
GET-only, SET-only, 80/20 mixed, varying payload sizes including web objects, uniform and skewed keys, connection counts, pipelining, TTL/eviction pressure, and 1/2/4/8/16 workers where hardware allows. Track ops/s, P50/P95/P99/P99.9, CPU, RSS, ops per core, scaling efficiency, object and byte hit rates. Capture versions, hardware, OS, commands, resource limits, settings and repeated results.

## Consequences
Use WSL2 for development and preliminary measurements. Official comparisons use controlled Linux hardware; shared CI runners are not strict absolute performance gates. Every relevant optimization needs before/after evidence.
