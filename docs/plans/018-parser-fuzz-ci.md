# Task 018 — RESP2 parser fuzzing, integration tests and CI gates

Status: approved for publication

## Goal and boundaries

Start from clean 1bfe7e1, 106 passes and one ignored measurement. Follow
[ADR-002](../adr/002-protocol.md), ADR-005, 008, 010 and
[ADR-011](../adr/011-testing.md). Exercise parser conformance and public
behavior with synthetic inputs. No new commands, release or deployment.

## Decisions

Keep reproducible regression tests in the stable workspace and isolate
cargo-fuzz tooling from production. Use the same bounded campaign locally
and in read-only CI. Never publish raw inputs or generated artifacts.
Revert the task commit to roll back test tooling.

## Acceptance and progress

- [x] Assert framing, fragmentation, binary round trips and limits.
- [x] Exercise the release server through loopback and verify shutdown.
- [x] Run the bounded campaign, synthetic controls and local gates.

## Handoff

Maintainer approved Task 018 and the exact NCSA grant before commit.

## Dependency review

The separate fuzz lockfile pins crates.io libfuzzer-sys 0.4.13, declared
(MIT OR Apache-2.0) AND NCSA. Select MIT plus the approved exact NCSA grant.
The bundled LLVM sources carry Apache-2.0 WITH LLVM-exception headers.
Retain applicable copyright, attribution, license and disclaimer notices
with any redistribution, including accompanying binary documentation.
Do not imply endorsement. Recheck notices before changing versions or
distributing tooling. No fuzz dependency enters the release graph.
See the [parser gate](../development/HARNESS.md#resp2-parser-gate).
