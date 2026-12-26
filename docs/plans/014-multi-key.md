# Task 014 — Ordered pipelines and single-owner batches

Status: review

## Goal and boundaries

Clean 662ee5a, 85 baseline passes and one ignored measurement. Follow
[ADR-002](../adr/002-protocol.md), [ADR-003](../adr/003-concurrency.md)
and [ADR-008](../adr/008-networking.md). No distributed transaction,
public slot mapping, concurrent pipeline execution or publication.

## Decisions

Validate arity, then route every key before execution. Reject mixed owners
with CROSSSLOT without touching storage. A sequential fan-out could expose
partial writes or a torn read. Execute one synchronous owner operation,
directly or through one bounded queue slot. Sample time once. Preserve
connection order across local, remote and failed commands.

MGET returns ordered nullable values with a 1 MiB aggregate payload limit.
EXISTS counts occurrences and DEL counts live removals. MSET keeps the
last pair per key, removes TTLs and preflights the complete final state
including eviction before changing live rows. Roll back by reverting the
command change and restarting (volatile data is lost).

## Acceptance and progress

- [x] Exercise pipelines, duplicates, expiry and mixed-owner rejection.
- [x] Verify atomic admission, failure and bounded replies.
- [x] Run local gates and security review.

## Handoff

The public command references for [MGET](https://redis.io/docs/latest/commands/mget/),
[MSET](https://redis.io/docs/latest/commands/mset/),
[DEL](https://redis.io/docs/latest/commands/del/) and
[EXISTS](https://redis.io/docs/latest/commands/exists/) inform the subset.
Cross-owner transactions remain unsupported. Review admission, expiry,
dropped replies and pipeline recovery. Await approval before commit.
