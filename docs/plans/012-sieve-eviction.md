# Task 012 — SIEVE eviction

Status: review

## Goal and boundaries

Start from clean 5eab169. Baseline cargo test --workspace --locked passed
57 tests with one ignored manual measurement. Add opt-in per-owner SIEVE
under [ADR-007](../adr/007-eviction.md). Keep noeviction as the startup
default pending [comparative evidence](../adr/011-testing.md). Exclude
LRU, global coordination, auto-tuning and protocol changes.

## Decisions

Use safe Rust and shard-local insertion order with stable sequence numbers.
Share key bytes with the order index, never the value. A visited bit avoids
relinking on a hit. Charge policy metadata under the [storage model](../architecture/MEMORY.md).
Limit scans, protect the target and preflight victims before committing.
Reverting to noeviction at restart disables live eviction. Restart loses
in-memory state.

## Acceptance and progress

- [x] Verify hand order, second chances, bounded work and victim selection.
- [x] Exercise TTL, replacement, condition failure, accounting and OOM.
- [x] Check local and routed RESP2 behavior and configuration.
- [x] Run the local gate and security review before publication approval.

## Handoff

Working changes are ready for maintainer review. See the evidence below.

## Implementation and evidence

Use BEECACHE_EVICTION=sieve to opt in. Missing or explicit noeviction
keeps the previous behavior. Reject other names. The map and SIEVE order
share one Arc key allocation. This evolves the initial conceptual key
layout in [ADR-004](../adr/004-storage.md). The larger row and key header
affect both policies. A B-tree gives stable insertion order without unsafe
links or duplicate key bytes. Its internal allocator costs remain estimated
only in part. Reads mark one flag, with no movement or cross-worker lock.

A release-mode WSL2 diagnostic exposed repeated full-table rebuilds.
The initial prototype filled 28,672 usable slots and took about 914 ms
for 1,000 more unique SETs. By default reserve one eighth of usable slots in larger
SIEVE tables for churn. With a 3,950,864-byte shard, preload keys 0..28672
as little-endian u32 with one-byte values, then time keys 28672..29672
while checking length and budget. Three local trials retained 25,088 keys
and took 0.58–0.70 ms for the timed phase. The initial prototype sized
its budget from the full layout. These are diagnostic runs with different
occupancy and a changed inline layout. No general speedup or default policy
decision follows. Revisit headroom and byte hit rates under ADR-011.

- cargo test --locked sieve exercises ordering, churn, protected targets,
  multi-victim writes, deadline cleanup, bounded OOM, configuration,
  owner isolation and RESP2 recovery.
- Two loopback clients alternated 100 distinct 4 KiB SETs under a 32 KiB
  total budget. Both noeviction variants accepted four. SIEVE accepted
  all 100 through replacement. The other client read each admitted value.
  Invalid policy startup failed. Full release smoke and local gates apply.
- Local Security Review (self-review), working changes from 5eab169.
  Traced direct Session and queued Client operations through the same
  owner. The hand cannot cross shards or suspend with borrowed state.
  A capped scan can return OOM while aging hits. Reservation precedes
  live removal. No new dependency, unsafe block or listener change.
  Remaining risks include large-key hashing, synchronous table transfers
  and transient allocations. No confirmed blocker remains.

Await maintainer approval. Recheck the committed diff and gates before
publication. Track hosted reviews separately per the availability policy.

## Configurable reserve

The maintainer requested an override while retaining the 12.5% default.
BEECACHE_SIEVE_RESERVE_PERCENT adjusts SIEVE at startup only. The Rust API
accepts a validated SieveReserve. The [memory model](../architecture/MEMORY.md)
defines fractional rounding and the small-table floor. Fixed-budget tests
compare 0%, 3.125%, 6.25%, 12.5%, 25% and 99.999%. Check invalid input,
rounding boundaries and overflow before publication. Earlier diagnostic
timings describe the original fixed-margin implementation.
