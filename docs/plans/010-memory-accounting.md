# Task 010 - Per-shard memory accounting

Status: review

## Goal and boundaries

Expose constant-time physical usage per shard. Start from clean origin/main
304bfbf after PR #6, no open PRs. Baseline cargo test --workspace --locked
passed 42, ignored 1. Exclude budgets, eviction, tuning, metrics, comparisons,
ADR edits and publication without approval.

## Decisions

Follow ADRs 003-007 in the [index](../adr/README.md). Maintain local byte
deltas and read table layout directly. Compact accepted Bytes to bound
retention at the cost of a copy. Check arithmetic to surface drift.
Rollback by reverting storage changes together, no persisted state.

## Acceptance and progress

- [x] Compare snapshots with test-only scans after mutations and rejections.
- [x] Check expiry and cancellation, growth, retention and arithmetic failures.
- [x] Run ./scripts/dev.sh check and inspect the diff.

## Handoff

[Model](../architecture/MEMORY.md) and [map](../architecture/MAP.md) updated.
Storage, wheel and accounting tests cover growth, binary data, large and
empty values, isolated shards, repeated writes, rejected conditions, checked
arithmetic, renewed and stale events and partial batches. Seven tests passed
with cargo test --locked accounting. Test-only scans check physical contents.

The first container gate found a pointer identity expectation in
src/engine/tests.rs. Shared input has opaque backing size. Updated the test
to require independent stored bytes and shared consecutive GETs, preserving
the original content and post-delete checks. Accepted SET now pays a copy.

Podman image 5b3df14dde88, Rust/Cargo 1.100.1, Python 3.13.5,
Gitleaks 8.30.1 and cargo-deny 0.22.3. Full ./scripts/dev.sh check rerun
passed Gitleaks, dependency checks, docs, formatting, architecture, Clippy,
49 tests, release build, RESP2 smoke, shutdown and whitespace. One manual
wall-clock measurement ignored. One existing bans warning confirmed with
cargo tree --duplicates --target all --locked (windows-link 0.2.1 and
0.101.0). No dependency changes. Image scan and synthetic controls outside
scope because infrastructure and security tools are unchanged.

Private node and allocator costs remain unknown. No RSS guarantee.
Await maintainer approval for commit and publication. Repeat the full gate
on the commit before pushing, opening one PR to main and requesting Codex
review. Merge remains with the maintainer.
