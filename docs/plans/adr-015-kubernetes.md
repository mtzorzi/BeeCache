# ADR-015 — Kubernetes and distribution boundaries

Status: complete

## Goal and boundaries

Document the standalone installation contract and expand deferred research.
Start from clean bb4b33a. No implementation, pipeline or release changes.
Baseline cargo test --workspace --locked passed (57 passed, one ignored).

## Decisions

[ADR-015](../adr/015-kubernetes.md) trades upgrade availability for a
simpler standalone rollout. [ADR-013](../adr/013-availability.md) defers
distributed ownership.
Earlier accepted decisions remain unchanged.

## Acceptance and progress

- [x] Document replica rejection, missing limits, restart loss and split-brain.
- [x] Separate M3, release and future work without reordering existing tasks.
- [x] Record local gate evidence in the worktree handoff before review.

## Handoff

The maintainer accepted ADR-015 v1 and the deferred ADR-013 revision. Helm and failure-injection tests require
future implementations. Repeat local gates on the approved commit before push.
