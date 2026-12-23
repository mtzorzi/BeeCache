# Task 009 — Conditional SET

Status: review

## Goal and boundaries

Start from clean ec167af after PR #5. Baseline passed 38 tests with one
manual timing test ignored. Support NX and XX with optional EX or PX on
binary keys and values. Record completed harness work and sequence 009–014.
Exclude conditional EXPIRE, GET/KEEPTTL options, eviction and multi-key work.

## Decisions

Follow [RESP2](../adr/002-protocol.md), [ownership](../adr/003-concurrency.md),
[storage](../adr/004-storage.md), [expiration](../adr/006-expiration.md) and
[routing](../adr/008-networking.md). Separate EXISTS and SET requests race.
Send one command and decide with one clock sample and one entry lookup.
Preserve existing APIs. Validate options before mutation, including on a
condition miss. Use [SET semantics](https://redis.io/docs/latest/commands/set/)
with a strict subset allowing only one condition and one expiration.
Roll back by reverting the task changes together.

## Acceptance and progress

Check paused deadlines, cancellation of stale events, invalid TTL, binary
pipelines, local and remote paths, a single winner under contention and
the release smoke. Revalidate the local gate before review and publication.

## Handoff

- One Set message carries the condition and optional TTL. The owner checks
  logical existence and replaces an entry synchronously. Existing set and
  set_expiring APIs delegate to the same operation.
- Ubuntu WSL2 amd64, Rust 1.100.1 and rootless Podman 5.7.0. Both
  `./scripts/check-local.sh` and `./scripts/dev.sh check` passed. Each ran
  42 tests (35 library and 7 binary) with one manual timing test ignored,
  formatting, architecture/Clippy, docs, whitespace and release TCP smoke.
- Gitleaks 8.30.1 and cargo-deny 0.22.3 passed with the existing duplicate
  dependency warning. All nine native synthetic security controls passed.
- Ten focused runs of exactly_one_concurrent_nx_wins passed. Each raced
  32 clients at queue capacity one with one and four workers. Paused-clock
  coverage includes a miss one millisecond before expiry, the exact
  deadline before cleanup and cancellation of the previous event.
  The release smoke checks the winning value over two real connections.
- Scope is the documented RESP2 subset. No full Redis compatibility claim,
  external differential suite, benchmark or new container build. No image
  infrastructure changes. Await human approval before commit, push and PR.
