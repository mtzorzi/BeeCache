# Task 011 - Storage budgets and noeviction

Status: review

## Goal and boundaries

Start from clean origin/main a8ad967 after PR #7. No open PRs. Baseline
cargo test --workspace --locked passed 49 with one manual measurement ignored.
Enforce physical per-owner charges on SET and EXPIRE. Exclude live eviction,
redistribution, tuning, persistence, metrics, benchmarks and pipeline changes.
Publication and merge require separate approvals.

## Decisions

Follow [ADRs 003–007](../adr/README.md) and [accounting](../architecture/MEMORY.md).
Split 64 MiB by default. Use a fallible candidate table on growth to measure
actual layout before transfer. Accept transient overlap to avoid guessing
private bucket geometry or growing a live table on rejection. Retry once
after bounded wheel cleanup. Revert storage, engine and wire changes together
if admission breaks atomicity.

## Acceptance and progress

- [x] Check exact limits, growth, rejection, expiry, routing and RESP2 recovery.
- [x] Inspect changes and run ./scripts/dev.sh check.

## Handoff

Storage now returns typed write errors. Direct and queued sessions map them
to the same RESP2 behavior. The wheel checks the unfinished tick without
advancing past live events. One cached layout avoids repeating rejected
growth reservations. [Map](../architecture/MAP.md) and README updated.

- cargo test --locked budget passed nine matches including eight new tests
  and an existing parser test. Growth tests cover rejection one byte short,
  repeated rejection and a smaller accepted retry. Paused time checks
  preservation of TTL and one-batch recovery. Two successive connections
  exercise local and routed OOM responses, GET, TTL, DEL and PING.
- Initial targeted Clippy flagged an unnecessary literal unwrap in a test.
  Fixed and reran with warnings denied successfully.
- Podman 5b3df14dde88, Rust/Cargo 1.100.1, Python 3.13.5, Gitleaks 8.30.1,
  cargo-deny 0.22.3. ./scripts/dev.sh check passed Gitleaks, dependencies,
  docs, fmt, architecture, Clippy, 57 tests, release build, RESP2 smoke,
  shutdown and whitespace. One manual wall-clock measurement ignored.
  One pre-existing bans warning for windows-link 0.2.1 and 0.101.0 verified
  with cargo tree --duplicates --target all --locked. Dependencies unchanged.
- Container release startup returned exit 1 for empty, zero, one byte,
  negative, nonnumeric and overflowing BEECACHE_STORAGE_BYTES values.
- No infrastructure or scanner changes, so image and synthetic control
  gates do not apply. No comparative measurements.

Limits cover committed charges. Temporary growth can increase RSS and
rehashing can stall an owner. Capacity overflow was exercised through
try_reserve. Real allocator exhaustion was not induced. Infallible allocation
and unmodeled overhead remain risks. Await maintainer approval to commit,
rerun gates, push, open one PR to main and request Codex review. No merge.
