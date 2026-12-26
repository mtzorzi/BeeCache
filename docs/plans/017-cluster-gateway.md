# ADR-017 - Cluster and Gateway design review

Status: complete

## Goal and boundaries

Document future options in English from clean origin/main at 2d1c784.
Baseline workspace tests passed (85 passed, one ignored). Keep standalone
V0.1 tasks, runtime, charts, dependencies and delivery tooling unchanged.

## Decisions

[Leaderless replication](../adr/013-availability.md) trades immediate
visibility for availability. The [optional Gateway](../adr/017-gateway.md)
adds a coherence boundary. Either proposal can be withdrawn independently
by revising the future sections and index without a runtime migration.

## Acceptance and progress

- [x] Trace concurrent NX, stale rejoin and delayed L1 fills in the proposals.
- [x] Separate future Kubernetes evolution from the accepted v1 contract.
- [x] Local gate passed with a duplicate crate warning. Repeat on the final commit.

## Handoff

The maintainer approved ADR-015 v2. ADR-013 and ADR-017 remain deferred.
