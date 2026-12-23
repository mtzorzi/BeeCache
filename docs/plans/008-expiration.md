# Task 008 — TTL & Expiration

Status: complete

## Goal and boundaries

Start at d27f824 with 31 passing tests and no previous edits. Implement
SET EX/PX, EXPIRE, TTL, PTTL and PERSIST under ADR-002, 004, 006 and 008.
Exclude NX/XX, eviction, persistence and comparative benchmarks.

## Decisions

The owner computes the deadline at execution. Reads enforce logical absence.
A per-shard wheel with ordered buckets supports cancellation and long deadlines
without per-key tasks or global scans. Keep plain SET and DEL behavior for
live entries. Roll back this change as a unit if protocol or lifecycle checks fail.

## Acceptance and progress

- [x] Test boundaries, cancellation, replacements and bounded active cleanup.
- [x] Exercise local and queued operations and RESP2 error semantics.
- [x] Measure cleanup resolution locally and run all quality gates.

## Handoff

The maintainer approved Task 008 for publication.

## Evidence

- The local gate passed with 38 automated tests, release smoke, license,
  architecture and documentation checks. The manual test below ran separately.
- With redis-cli 8.0.5 and a 60-second cleanup interval, EXPIRE 1 and SET PX 50
  became invisible before the next sweep. PERSIST removed the deadline.
  Invalid SET PX 0 returned an error and the next PING succeeded.
- Run `cargo test --locked --release --lib measure_reclamation_lag -- --ignored --nocapture`
  for the local cadence experiment. On WSL, 40 sequential deadlines from
  1 to 40 ms per interval produced observed P95 cleanup lag of 7.146, 10.897
  and 20.801 ms at 5, 10 and 20 ms respectively. The observation includes
  runtime scheduling and polling. The 10 ms default halves scheduled ticks
  relative to 5 ms while avoiding the longer observed lag of 20 ms.
  This is a provisional choice, not a latency guarantee or CPU measurement.
- Each active deadline adds an owned key copy and ordered bucket metadata.
  Simultaneous expiry beyond the batch budget can delay reclamation.
  The interval is configurable independently of logical deadlines.
  No dependency packages were added. Tokio time is enabled in production
  and test-util is enabled for virtual clock tests.
