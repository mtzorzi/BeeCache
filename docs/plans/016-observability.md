# Task 016 — Observability

Status: review

## Goal and boundaries

Start M3 from clean f8b981d, 99 tests passed and one ignored measurement.
Follow [ADR-009](../adr/009-observability.md), ADR-003, 005, 008, 010,
011 and 015. Keep RESP2 separate. No tracing, authentication, dashboards,
cluster deployment or publication.

## Decisions

Collect on the worker and publish bounded periodic snapshots. Avoid per-key
labels and per-command logging. Serve a separate loopback HTTP listener.
Liveness stays independent of load. Withdraw readiness on pressure,
sustained saturation, stale workers and shutdown. Emit JSON events on stdout.
Rollback requires reverting and restarting, losing volatile data.

## Acceptance and progress

- [x] Test bounded HTTP, probe transitions, metrics and redaction.
- [x] Compare instrumented and baseline release builds locally.
- [x] Run local gates and security review.

## Handoff

The release harness checks all three endpoints. A separate WSL exercise
verified saturation, recovery, redaction and SIGTERM. Alternating release
runs against f8b981d used one worker, one client and 32 MiB storage,
80% GET, 20% SET, 128-byte values and batches of 160 commands. Six runs
per build showed overlapping throughput ranges. No production claim.
httparse and serde_json and the resolved additions offer MIT licensing.
Live Kubernetes probes and controlled Linux benchmarks remain pending.
Await approval before commit.
