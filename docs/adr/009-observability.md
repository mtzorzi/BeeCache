# ADR-009 — Observability
Status: Accepted

## Decision
Expose Prometheus metrics and structured logs. Workers maintain local counters and publish periodic snapshots to a management endpoint, avoiding shared global hot-path updates where practical. Keep label cardinality bounded; never label by arbitrary keys or client identifiers.

Separate HTTP management listener with /metrics, /healthz and /readyz; localhost by default, explicit configuration for Kubernetes probes/scraping. Measure command traffic, errors, latency, hits/misses, bytes and object counts, expiry, eviction, connections, queue pressure, shard balance, autotuning and effective resource budget. Distinguish engine-accounted bytes, process RSS and cgroup memory.

Structured JSON logs for startup configuration and relevant operational events. No raw keys, values, credentials or per-request logging by default.

## Non-goals
No distributed tracing / OpenTelemetry tracing in V0.1. The Rust logging implementation is an internal choice, not a requirement for distributed tracing. Measure instrumentation overhead.
