# PERF-002 — Regression investigation and configurable reply retention

Status: review

**Decision.** Submit the revised candidate for review. The original P32 signal
reproduced. The revised P32 result is smaller and mixed across pairs.
P64 throughput improved by ratio of medians, while tail preservation
remains unproven. No general performance approval.

## Goal and boundaries

Recheck the P32 and P64 throughput losses on mixed 64-byte
traffic. Include P16 for its P99.9 signal, mixed 1024 P64 and SET 1024
P64. Distinguish an implementation effect from ordinary pair-to-pair
variation. The [first study](PERF-002-buffer-reuse.md) is historical.
It used the same base and an earlier working candidate.

Base, merge base with origin/main and HEAD at the start of this follow-up
were 4c3e029ad06fae24cb3ad7ac66991be7ac90bbda. No staged changes.
The working tree contained the first PERF-002 implementation, tests
and documentation. Verified its measured server patch and both SHA-256
digests before starting. The initial investigation was local.
The maintainer later authorized a branch push and PR. Preserve the PERF-001 boundaries, protocol behavior,
worker ownership, routing, queue limits, storage and dependencies.

## Decisions

- [ADR-005](../adr/005-autotuning.md). Use the existing memory tiers as
  automatic ceilings. Below 128 MiB target allow 2 KiB per encoder,
  below 512 MiB allow 4 KiB, otherwise 8 KiB. These are startup limits.
  The size of a recent read has no effect on whether a reply is reusable.
  The operator can reduce the ceiling through
  [reply_buffer_limit_bytes](../../README.md#reply-buffer-retention).
  Accept auto or positive sizes using the storage units. Select the minimum
  once at startup. Reject invalid sizes and never round the requested cap up.
  Expose the effective value in the resources event and Prometheus.
- [ADR-002](../adr/002-protocol.md). The serializer first writes the
  variable-width length. Reserve the payload and terminating CRLF together.
  This removes the 12-byte estimate and a second match on the reply type
  in the server. A cold allocation can still grow while writing a header.
  The same code handles nested bulk values. No decoder change.
- [ADR-003](../adr/003-concurrency.md) and [ADR-008](../adr/008-networking.md).
  Retain the allocation within its bound after copying or flushing. Drop it
  when capacity exceeds the bound. A pending write can still own a large
  reply. Tiny configured caps can force repeated allocation. No lock, pool,
  timer or change to the 32-reply, 8192-byte and 100-microsecond budgets.
  See [memory](../architecture/MEMORY.md). To undo an operator cap set
  auto. To undo the implementation revert the network and planning changes
  together and remove the new setting before running an older executable.

## Reproduction

Locked release builds, Rust 1.100.1, memtier 2.6.2 on Ubuntu 26.04.1
WSL2. Use the [first protocol](PERF-002-buffer-reuse.md#measurement-protocol).
One worker on logical CPU 2, generator on 4,6,8,10. Four threads with
16 clients each. Fresh processes, 64 MiB storage, noeviction, queue 128,
96 connection limit, no AUTH, TLS or persistence. Preload 10,000 sequential
keys at P32, warm up with 1000 random requests per client, then run for
30 seconds. Mixed means 80% GET, 20% SET. The revised series uses the
automatic configuration, including an 8 KiB effective retention ceiling.
No timing run uses the optional override. Two seconds between trials.

Alternate the first binary by cell and round. Shuffle cells with
Random(3 + round). Run three new pairs per cell for each comparison.
The replication uses the unchanged first candidate. The revision
compares the new build with fresh runs of the same baseline. It adds
both mixed P1 controls, mixed 1024 P16 and GET 1024 P16. The candidates
ran in separate blocks. Compare each to its paired baseline. No outliers
discarded. The archive keeps the earlier data separate, including all six
earlier SET pairs. No Redis rerun or official performance claim.

| Binary | SHA-256 |
|---|---|
| adaptive | b12e22bc55a53b258558913ef9e78ed524c9073b764c68ccfff761155b46cd56 |
| after | 013057f937053162fd1b81bbbec8296ebb28740db3639cff330197643fffa2c9 |
| before | 5bc78e26bf4d40094078cd2dd01e3191acf8250262a5feb3b4e128b80a4e7c88 |
| reserve | e42d6a009baaaddd6c16a37fff56ca837882da05d3abb765753b84b500827ccd |
| retain | 638146d38f03e7c9a3aa737e2dfab2c96d19c9c515484a4b1307c620f6f01804 |

## Matched measurements

All 84 new 30-second trials completed with 1,163,781,391 timed operations
and zero client errors, server errors or misses. Verify counts against
all three phases before clean shutdown. Compare medians of individual
runs. Losses count paired throughput declines. Latencies are client
milliseconds. RSS is peak sampled every 10 ms. Positive RSS deltas
indicate growth. Earlier metrics remain in the original plan.

### Original candidate replication

| Load, bytes, depth | Base ops/s | Test ops/s | Δ | Losses | P99 base / test | P99.9 base / test | Δ RSS MiB |
|---|---:|---:|---:|---:|---:|---:|---:|
| MIXED 64 P16 | 463,335 | 425,257 | -8.2% | 3/3 | 4.223 / 4.511 | 5.727 / 7.167 | -0.102 |
| MIXED 64 P32 | 718,113 | 668,420 | -6.9% | 3/3 | 5.439 / 6.111 | 8.511 / 9.983 | +0.027 |
| MIXED 64 P64 | 746,905 | 748,523 | +0.2% | 2/3 | 13.311 / 13.951 | 18.047 / 20.479 | +0.000 |
| MIXED 1024 P64 | 496,548 | 497,051 | +0.1% | 0/3 | 18.815 / 21.759 | 39.679 / 42.751 | +0.059 |
| SET 1024 P64 | 495,764 | 500,195 | +0.9% | 0/3 | 67.071 / 67.071 | 95.743 / 89.599 | -0.188 |

### Revised candidate versus the same base

| Load, bytes, depth | Base ops/s | Test ops/s | Δ | Losses | P99 base / test | P99.9 base / test | Δ RSS MiB |
|---|---:|---:|---:|---:|---:|---:|---:|
| MIXED 64 P1 | 53,780 | 51,523 | -4.2% | 2/3 | 2.127 / 1.951 | 3.727 / 2.735 | +0.000 |
| MIXED 64 P16 | 449,788 | 461,862 | +2.7% | 1/3 | 3.519 / 3.791 | 5.375 / 5.791 | -0.004 |
| MIXED 64 P32 | 684,458 | 675,782 | -1.3% | 2/3 | 6.399 / 5.375 | 11.391 / 7.711 | -0.004 |
| MIXED 64 P64 | 710,735 | 732,961 | +3.1% | 1/3 | 14.655 / 14.271 | 20.735 / 21.247 | -0.004 |
| GET 1024 P16 | 282,711 | 336,753 | +19.1% | 1/3 | 7.423 / 5.855 | 12.927 / 8.575 | +0.027 |
| MIXED 1024 P1 | 46,455 | 50,094 | +7.8% | 0/3 | 2.399 / 2.239 | 3.999 / 3.679 | +0.051 |
| MIXED 1024 P16 | 341,974 | 316,370 | -7.5% | 1/3 | 5.759 / 6.015 | 9.791 / 10.879 | +0.031 |
| MIXED 1024 P64 | 460,734 | 465,945 | +1.1% | 2/3 | 25.343 / 26.751 | 54.527 / 59.647 | -0.008 |
| SET 1024 P64 | 491,516 | 503,193 | +2.4% | 0/3 | 66.047 / 59.647 | 93.695 / 80.383 | -0.016 |

## Interpretation

The first candidate lost mixed 64-byte P32 throughput in all six pairs
across the two studies. This direction reproduced with both run orders.
The size varied from -1.3% in the first comparison of medians to -6.9%
in the replication. At P64 it lost five of six pairs, yet the replication
ratio of medians was +0.2%. This is weaker evidence for a stable loss.

For the revision at P32, paired throughput changes were -2.3%, +2.0%
and -1.3%. The ratio of medians was -1.3%. Client P99 and P99.9 fell
16.0% and 32.3%. At P64, throughput rose 3.1%, P99 fell 2.6% and P99.9
rose 2.5%. A 2.5% increase in the median can coexist with two of three
pairs improving because the median observations come from different
rounds. The P64 throughput loss did not repeat consistently on this build.

Mixed 64 P16 remains a concern. P99.9 rose 30.4% in the first comparison,
25.1% in the replication and 7.7% in the revision. P99 also rose in each
comparison. In mixed 1024 P64 the revised P99 and P99.9 rose 5.6% and
9.4%. SET 1024 P64 still has a long client tail despite improvements in
both median percentiles. Only four dispatches out of 90,291,045 exceeded
1 ms across those six SET processes, including warmup and preload.
Dispatch excludes decoding, socket writes, queueing before service and
client waits. This does not identify which interval caused a given stall.

Mixed 64 P1 lost 4.2% in median throughput but both tails improved
in all three pairs. Mixed 1024 P16 lost 7.5% by ratio of medians despite
higher throughput in two pairs. GET 1024 P16 gained 19.1% in median
throughput, with a loss in one of three pairs. That result is specific
to GET. There is no evidence of a uniform speedup.

## What the controls isolate

The original reserve-only change added about eight user instructions per
operation at both depths. Retention alone was within one instruction of
baseline. The revision was about two to three instructions above baseline.
The original sizing path has a small measurable cost. This evidence does
not explain the full magnitude of the throughput drops or establish the
cause of P99/P99.9. In particular, the byte-identical control ranged from
-12.9% to +45.7% against baseline at P32 in these short runs. A single
rotation can change the apparent direction. This range describes the
fixed-work diagnostics, not an error bar for the separate 30-second runs.
The revised P32 fixed-work CPU efficiency was 7.3% lower by ratio of
medians, so further verification is warranted even with fewer extra
instructions. The changed reservation does not eliminate every cost.

## Diagnostic controls

For mixed 64-byte P32 and P64, rotate six builds across six positions.
Each runs once in every position per depth. The control is byte-identical
to the baseline. Reserve adds only the first candidate's bulk reservation
and wrapper. Retain adds only its independent ceiling and recycling change.
After is that complete first candidate. Adaptive is the current build.
Use a fresh process per pass, 10k preload SETs then 64 clients with 20,000
requests each. Run perf stat separately from the timing series. Include
preload, startup and shutdown in user instructions and server CPU seconds.
The table reports medians and the range of paired throughput changes
against the baseline from the same rotation. Short fixed-work runs can
expose instruction differences but cannot establish 30-second tails.
Differences in machine code layout, randomized hashing and host scheduling
can affect all builds, including the two copies of the same baseline.

During setup a scratch build reused the release output path. A startup
configuration check caught the wrong artifact before the revised series.
Rebuilt the application from its own source, verified distinct hashes,
startup behavior and metrics, and isolated the scratch target in the
reproduction script. No invalid launch is included in measured results.

| P | Build | ops/s | Paired range | Instructions/op | Δ instructions | Δ ops/CPU s |
|---:|---|---:|---:|---:|---:|---:|
| 32 | before | 753,159 | +0.0% to +0.0% | 4,467.8 | +0.0% | +0.0% |
| 32 | control | 752,952 | -12.9% to +45.7% | 4,467.7 | -0.0% | +0.2% |
| 32 | reserve | 739,943 | -14.4% to +34.2% | 4,476.0 | +0.2% | -2.0% |
| 32 | retain | 737,161 | -24.5% to +20.6% | 4,467.8 | -0.0% | -2.4% |
| 32 | after | 709,981 | -35.6% to +29.9% | 4,475.8 | +0.2% | -5.1% |
| 32 | adaptive | 694,432 | -16.2% to +48.9% | 4,469.8 | +0.0% | -7.3% |
| 64 | before | 765,054 | +0.0% to +0.0% | 4,466.7 | +0.0% | +0.0% |
| 64 | control | 767,350 | -8.9% to +39.7% | 4,467.4 | +0.0% | -0.1% |
| 64 | reserve | 687,430 | -20.1% to +32.7% | 4,474.2 | +0.2% | -9.7% |
| 64 | retain | 768,929 | -23.6% to +37.0% | 4,466.6 | -0.0% | +0.5% |
| 64 | after | 716,292 | -10.4% to +8.8% | 4,472.5 | +0.1% | -6.8% |
| 64 | adaptive | 760,389 | -19.7% to +42.5% | 4,469.8 | +0.1% | -1.5% |

## Allocation and retention evidence

Heaptrack 1.5.0 ran with 10,000 preload SETs and 64,000 fixed commands
per process, outside all timed comparisons. On mixed 64 P32 the baseline,
original and revised builds made 466,904, 466,850 and 466,800 allocation
calls. At P64 the counts were 466,944, 466,991 and 466,907. Small replies
fit the initial read window even under the old retention rule. These
counts provide no evidence of substantial allocation churn at those sizes.

At GET 1024 P16 the counts were 614,675, 422,742 and 422,807. The
revision retained the 31.2% reduction. In a separate Valgrind 3.26.0
trace of one preload SET and 256 GETs, the corresponding realloc counts
were 636, 124 and 126. A trade-off appears at GET 65536 P1, with 642,
130 and 387 reallocations. Reserving after writing the header can cost
one extra growth per exceptional reply compared to the initial candidate.
Neither build retains that allocation after the send.

Three additional pairs with 256 connections, 1 MiB storage, a rejected
write, eight slow readers and TCP resets verified binary replies,
unrelated progress, new admission and absence of a trailing write.
RSS growth per session from startup was 6.64 KiB on both builds after
PING and 18.89 vs 23.92 KiB after 512 KiB replies and an idle wait.
These process figures include allocator pages and shared costs.
The operator cap applies to retained capacity, not RSS or wire size.

## Local Security Review

Self-review on the base above plus the uncommitted changes. Sensitive
network buffering and startup configuration. No confirmed defect found.

- Reviewed src/resources/config.rs and src/resources.rs through
  src/main.rs, src/server.rs and src/management/metrics.rs. Unknown
  options, zero, invalid sizes and overflow fail startup. An explicit
  ceiling cannot increase automatic memory allowance. CLI overrides
  environment, then TOML. The gauge exposes a single number without keys
  or per-session labels. Checked logs and diagnostics for sensitive data.
- Inspected src/resp2.rs and its tests against the base. The decoder
  is unchanged. Payload length originates from a valid slice and the
  protocol bounds still apply. The new reserve describes additional bytes
  after the header. It never uses an unchecked length from a partial frame.
  Large MGET replies and direct writes are still bounded by existing rules.
- Traced AUTH, TLS, local shard access, remote enqueue and cancellation.
  The session releases its borrow before awaiting a worker. A queued
  operation can outlive a disconnected client, as before. The send future
  owns the borrow until completion. The encoder clears only after copy or
  successful write. Errors and cancellation drop session state. No buffer
  crosses connections. Clearing does not securely erase memory. Reviewed
  src/server/tests.rs and scripts/check_transport.py alongside the code.
- Reviewed README.md, ROADMAP.md, both architecture updates and the two
  plans. No dependency, lockfile, CI, container or policy changes. No
  change to credential comparison, deadlines or storage admission.
  Slow TLS clients under simultaneous shutdown, hard cgroup exhaustion
  and non-WSL performance remain unverified. Tiny positive operator caps
  are valid but can materially increase alloc/free churn.

## Acceptance and handoff

- [x] Reproduce the original throughput signal and measure the revision.
  Verify original digests and isolate the original two changes.
- [x] Validate automatic tiers, explicit limits, invalid and overflowing
  sizes, configuration precedence and effective metrics. All ten additional
  launch checks passed, including large replies under a 777-byte cap.
- [x] Complete Local Security Review for this working change.
- [x] ./scripts/check-local.sh passed on WSL2. Gitleaks 8.30.1 and
  cargo-deny 0.22.3 passed with no errors. The same two existing warnings
  remain for duplicate windows-link versions and an unused license
  exception. Documentation, formatting, architecture, Clippy, whitespace,
  locked release, smoke, AUTH, TLS 1.2/1.3 and parser checks passed.
  120 workspace tests passed and one existing manual test was ignored.
- [x] python3 -B scripts/check_fuzz.py passed 20,000 ASan cases using
  nightly-2026-11-25 and cargo-fuzz 0.13.2. No image or scanner tooling
  changed, so image and synthetic scanner controls were outside scope.
- [ ] Demonstrate consistent small-value throughput and tail preservation.
  Retain for review. Do not consider the performance gate satisfied.

The follow-up package contains a standalone HTML report, 120 timed rows
including the 36 historical controls, all 60 paired deltas, fixed-work
results, profiling, stress and configuration evidence, the source patches
and the reproduction scripts. Checkpoints are under target/perf002/review.
The pull request tracks final commit checks and review evidence.
The maintainer retains the merge decision. No ADR change.

For PERF-003, replicate P1 and P16/32/64 on isolated Linux, separate
the generator and collect per-connection service gaps, read/write
suspension and worker scheduling times. Use the same ordering controls
and distinguish dispatch cost from client delay. Do not change scheduler
or batching policy based solely on these WSL2 tails.
