# Task 015 — Resource-aware startup and admission

Status: review

## Goal and boundaries

Finish M2 on clean 4518e38 (93 tests passed, one ignored). Follow
[ADR-005](../adr/005-autotuning.md), ADR-003, ADR-008 and ADR-010.
Keep loopback, the existing protocol bounds and fixed shard ownership.
Live Kubernetes validation remains M3. No publishing before approval.

## Decisions

Separate Linux discovery from deterministic sizing. Validate explicit
resource overrides against effective ceilings. Reserve descriptors and
model runtime, queues, buffers and storage before binding. Sample pressure
outside worker loops. Roll back by reverting and restarting (volatile data).

## Acceptance and progress

- [x] Exercise hierarchical limits, missing resources and invalid inputs.
- [x] Verify bounded admission and recovery under pressure.
- [x] Run local gates and security review.

## Handoff

Synthetic v1/v2 hierarchies cover tighter parents, cpusets and quotas.
Release checks exercised CLI over environment over TOML, a single active
connection, 300 KB round trip, low descriptor refusal and shutdown.
The TOML parser and its runtime dependencies provide MIT licenses.
Sizing constants remain estimates. Real container fixtures and Kubernetes
validation remain M3. Await maintainer approval.
