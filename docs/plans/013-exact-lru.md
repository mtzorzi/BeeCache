# Task 013 — Exact LRU per shard

Status: pending human review

## Goal and boundaries

Start from clean 9e782f8. The locked workspace baseline passed 76 tests
with one manual measurement ignored. Implement opt-in exact LRU under
[ADR-007](../adr/007-eviction.md). Keep noeviction as the default.
Exclude global recency, multi-key support and protocol changes.

## Decisions

Use a compact owner-local list indexed by position. Reuse key allocations,
the row identifier, TTL cleanup, bounded victim preflight and admission
checks. GET, EXISTS and successful SET promote. TTL metadata operations
and rejected writes preserve order. Track allocated slots under the
[storage model](../architecture/MEMORY.md). Switch back to noeviction
on restart to disable live eviction. A restart loses in-memory state.

## Acceptance and progress

- [x] Check order against a reference, including deletion and reuse.
- [x] Exercise expiry, conditions, failure atomicity and bounded work.
- [x] Verify owner isolation and RESP2 behavior.
- [x] Run local gates and Local Security Review before approval.

## Handoff

Nine focused tests passed including a 4,000-operation model comparison,
worker isolation and RESP2 recovery after OOM. See the storage model for
retained capacity and the Shard Sync compatibility change. No benchmark
claim. Keep noeviction as default. Await maintainer approval before commit.
