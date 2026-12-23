---
name: beecache-review
description: Review BeeCache Rust changes against accepted ADRs, focusing on shard ownership, bounded queues, shutdown, RESP2 semantics and regression evidence.
---

For a PR, verify its base and current head commit, then review the merge-base
diff through that head. Separate findings on prior revisions from current
issues. For a local review use the requested range or working changes,
including new files.
Read the relevant ADRs from the source map in docs/development/HARNESS.md.
In a review-only request report issues without editing the implementation.

- For ADR-003/008, trace one local and one remote operation through Session,
  Client, the worker inbox and the reply. Check that no shard borrow crosses
  await and that congestion cannot prevent shutdown. A bounded channel alone
  does not bound waiting producers. Check cancellation before and after admission.
- For ADR-002/004, distinguish absent and empty values, exact binary lengths,
  pipelined effects, EOF within a frame and malformed requests. Verify that a
  small stored value cannot pin an unrelated receive buffer.
- For ADR-005/010, account for idle connections, retained output buffers and
  error paths. Flag logs containing raw keys or values. For dependency changes
  check resolved features, license choices and notices against ADR-000.
- Run `./scripts/architecture.sh` for compiler and dependency checks. Use
  focused tests for review. Before publication require `./scripts/check-local.sh` and sanitized evidence. A PING rehearsal
  does not measure the storage path (ADR-011).

Lead with concrete findings in severity order. Give file and line, trigger,
observable consequence and a regression test. Distinguish confirmed failures
from untested risks. If no defect is found, say which paths remain unverified.
