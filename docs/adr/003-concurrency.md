# ADR-003 — Rust, Tokio and shared-nothing
Status: Accepted

## Decision
Rust is the implementation language. From the first functional engine, separate dedicated worker threads each own a shard and a Tokio current-thread runtime. Workers execute local operations without a global storage lock. Cross-worker communication is explicit. A one-worker configuration provides a baseline using the same architecture.

Worker count is selected at startup by autotuning, with explicit overrides. CPU affinity is a candidate optimization; do not force it before verifying portability and benefits.

## Consequences
Avoid blocking worker event loops. Measure scheduling, channel, allocator, parsing and networking costs. A later Linux-specific I/O implementation such as io_uring requires evidence. No assumption that thread-per-core or Rust alone guarantees superior performance.
