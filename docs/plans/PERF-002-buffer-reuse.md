# PERF-002 — Adaptive buffer reuse and allocation optimization

Status: review

**Historical measurements.** This document describes the first candidate.
See the [regression investigation](PERF-002-regression-review.md)
for the current implementation, operator limit, validation and decision.

**Decision.** Keep the candidate locally for the measured GET benefit.
At 1024 bytes and P16, allocation calls fell 31.2% in the fixed profile
and median throughput rose 12.1% in the timed comparison. Tail latency
and small-value throughput still require review before acceptance.

## Goal and boundaries

Measure connection-local RESP2 buffer reuse after [PERF-001](PERF-001-resp2-batching.md).
Clean main and fetched origin/main at 4c3e029ad06fae24cb3ad7ac66991be7ac90bbda.
No open PRs. Initial cargo test --workspace --locked passed 113 tests,
one ignored. No parser, storage, hashing, routing, protocol, dependency or
batch limit changes. Local work only. No commit, push or publication.

## Decisions

- [ADR-005](../adr/005-autotuning.md) and [memory model](../architecture/MEMORY.md).
  Inspect growth, initialization, idle retention and exceptional replies
  within the 4 MiB session estimate. Measure live capacity separately from RSS.
- [ADR-003](../adr/003-concurrency.md), [ADR-004](../adr/004-storage.md)
  and [ADR-008](../adr/008-networking.md). Preserve local ownership, bounded
  dispatch, cancellation and write backpressure.
- [ADR-002](../adr/002-protocol.md), [ADR-009](../adr/009-observability.md)
  and [ADR-010](../adr/010-security.md). Verify binary framing, per-command
  access control, accounting and transport behavior.
- [ADR-011](../adr/011-testing.md). Profile separately from timing. Short
  GET, SET and mixed trials precede three alternating 30-second pairs per
  confirmation cell on WSL2. Keep only reproducible benefits.

## Investigation before implementation

The [existing handler](../../src/server.rs) zero-initializes 1 KiB for
reads. Only a full read can double it, up to 2, 4 or 8 KiB according
to startup resources. At most 8 KiB of read slots are initialized over
the session, excluding allocator copies. The decoder owns partial data
separately. The lazy batch grows in powers of two and clears after a
successful flush. Neither buffer is zeroed on every command. No evidence
supported changing them or introducing uninitialized reads.

The individual BytesMut encoder used clear before the next command and
discarded capacity above the current read length after copying or sending.
GET requests are short enough to keep reads at 1 KiB. SET traffic tends
to expand the read window. With a fresh encoder the 1024-byte GET header
and payload grew to 1031 bytes and the trailing CRLF forced growth to
2062. Valgrind recorded both realloc sizes **256 times each** in a
256-GET P16 run. The same pattern reached 8206 bytes for a 4096-byte
value. The initial 30-cell pilot and profiles preceded Rust edits.

## Implementation and trade-offs

Reserve the single bulk value plus up to 12 framing bytes together
(dollar sign, seven digits, two CRLF pairs). The bound comes from
the 1 MiB protocol limit. A connection keeps the encoder high-water
mark up to 8192 bytes, independent of reads. Clear after successful use.
Drop larger capacity before the next decode or idle read. The ceiling
matches the prior maximum possible retention and covers the measured
4 KiB case. No preallocation, timer, per-command decay, pool or feedback
controller. Alternating small and medium replies reuse capacity.
Exceptional replies still allocate on each use. MGET retains its
existing incremental encoding and uses the same recycling rule.

The batch still stops at 32 replies, 8192 bytes or 100 microseconds
checked at command boundaries. Single large replies and AUTH bypass
the batch. These boundaries, dispatch order and the read window are
unchanged. Between complete operations the three buffers together retain
at most 24 KiB per session (24 MiB for 1024 sessions at the largest read
setting). This is part of the 4 MiB session estimate. It excludes live
large responses, incomplete frames, socket queues, TLS and allocator costs.
Rollback consists of reverting this localized encoder policy and its
policy-specific checks. No migration or configuration change is needed.

## Measurement protocol

Preliminary WSL2 on Ubuntu 26.04.1, kernel 6.18.58.1, i7-9750H, 12 logical
CPUs, 7860 MiB guest memory, no cgroup CPU or memory cap. Rust 1.100.1,
cargo build --release --locked and memtier 2.6.2. SHA-256 digests follow.

- Before 5bc78e26bf4d40094078cd2dd01e3191acf8250262a5feb3b4e128b80a4e7c88
- After 013057f937053162fd1b81bbbec8296ebb28740db3639cff330197643fffa2c9

Use the [PERF-001 commands](PERF-001-resp2-batching.md#measurement-protocol)
with a fresh loopback process per run, payload 64 or 1024 bytes,
one worker on CPU 2, four client threads on 4,6,8,10 and 16 clients per
thread. Storage 64 MiB, noeviction, 96 connection limit, queue 128,
10 ms tick, 8 KiB maximum read, no AUTH, TLS or persistence. Preload
10,000 sequential keys at P32, warm up with 1000 random requests per
connection. Distinct default client seeds. SET:GET ratios 0:1, 1:0 and
1:4. The 75% process target varies with available memory.

Initial scan of all 30 baseline cells for two seconds each, then 18
alternating short pairs across both sizes, all three workloads and
P1/16/64. These runs screened variability and are excluded below.
SET 64 P1 fell 24.4% in that pair, so it received a long control.
Phase B uses three 30-second pairs per row group, with Python
Random(round) shuffling cells and each pair reversing order on the next
round. Sleep two seconds between long runs. Repeat the high-tail SET
cell separately in rounds 4–6. No outlier exclusions.

Report medians of individual run statistics, latency in ms. CPU is
process user plus system ticks over elapsed wall time around timed
memtier, including client startup and teardown. Efficiency divides
completed operations by server CPU seconds. Sample RSS every 10 ms.
Short peaks can escape sampling. Verify client success, zero misses,
zero server and connection errors, all three phases against worker
counters, and clean SIGTERM. Shared load generation, scheduling, CPU
frequency, allocator state and random hashing limit inference.

## Phase B results

66 timed runs and 751,087,659 operations. No errors or misses.
The first table compares medians. The second gives throughput ranges,
paired changes and counts of higher throughput. All data are preliminary.

| Load, bytes, depth | Build | ops/s | Δ | ops/CPU s | P50 | P95 | P99 | P99.9 | CPU % | RSS MiB |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| MIXED 64 P1 | before | 50,639 | — | 50,673 | 1.255 | 1.639 | 1.911 | 2.479 | 99.8 | 7.17 |
| MIXED 64 P1 | after | 52,452 | +3.6% | 52,523 | 1.223 | 1.551 | 1.807 | 2.335 | 99.8 | 7.39 |
| MIXED 64 P16 | before | 427,076 | — | 427,092 | 2.367 | 2.895 | 3.887 | 5.375 | 99.8 | 7.20 |
| MIXED 64 P16 | after | 454,917 | +6.5% | 454,934 | 2.127 | 3.023 | 4.319 | 7.007 | 99.9 | 7.43 |
| MIXED 64 P32 | before | 751,926 | — | 752,208 | 2.639 | 3.407 | 4.191 | 5.567 | 99.9 | 7.49 |
| MIXED 64 P32 | after | 742,516 | -1.3% | 742,799 | 2.687 | 3.535 | 3.951 | 4.927 | 99.9 | 7.53 |
| MIXED 64 P64 | before | 790,147 | — | 790,494 | 5.087 | 9.791 | 12.095 | 15.615 | 99.8 | 7.79 |
| MIXED 64 P64 | after | 770,829 | -2.4% | 771,162 | 5.279 | 9.919 | 12.159 | 15.935 | 96.6 | 7.90 |
| SET 64 P1 | before | 49,868 | — | 49,869 | 1.287 | 1.607 | 1.807 | 2.143 | 99.9 | 6.82 |
| SET 64 P1 | after | 49,516 | -0.7% | 49,533 | 1.295 | 1.599 | 1.767 | 2.143 | 99.9 | 7.11 |
| GET 1024 P16 | before | 304,986 | — | 305,206 | 3.247 | 4.191 | 5.439 | 7.871 | 99.8 | 16.88 |
| GET 1024 P16 | after | 341,784 | +12.1% | 342,030 | 2.943 | 3.567 | 4.015 | 5.855 | 99.8 | 17.34 |
| MIXED 1024 P1 | before | 46,861 | — | 46,878 | 1.367 | 1.671 | 1.927 | 2.367 | 99.9 | 16.49 |
| MIXED 1024 P1 | after | 49,568 | +5.8% | 49,602 | 1.287 | 1.623 | 1.799 | 2.143 | 99.9 | 16.71 |
| MIXED 1024 P16 | before | 355,132 | — | 355,627 | 2.847 | 3.567 | 4.047 | 6.047 | 99.8 | 17.64 |
| MIXED 1024 P16 | after | 362,763 | +2.1% | 363,018 | 2.735 | 3.551 | 4.015 | 5.887 | 99.8 | 17.90 |
| MIXED 1024 P32 | before | 384,963 | — | 385,379 | 5.087 | 7.167 | 11.007 | 16.895 | 99.8 | 17.39 |
| MIXED 1024 P32 | after | 416,878 | +8.3% | 416,917 | 4.831 | 5.663 | 6.303 | 10.047 | 99.8 | 17.78 |
| MIXED 1024 P64 | before | 495,344 | — | 495,341 | 8.319 | 11.839 | 15.039 | 36.863 | 96.7 | 17.65 |
| MIXED 1024 P64 | after | 501,062 | +1.2% | 501,142 | 8.255 | 12.159 | 17.919 | 35.583 | 96.7 | 17.78 |
| SET 1024 P64 | before | 512,760 | — | 513,039 | 0.119 | 41.727 | 64.511 | 87.039 | 96.6 | 16.64 |
| SET 1024 P64 | after | 515,118 | +0.5% | 515,046 | 0.119 | 43.775 | 67.583 | 86.015 | 96.7 | 16.77 |

| Load, bytes, depth | Before range | After range | Paired Δ range | Wins | Δ P99 | Δ P99.9 |
|---|---:|---:|---:|---:|---:|---:|
| MIXED 64 P1 | 50,066–50,792 | 50,296–53,395 | +0.5% to +5.1% | 3/3 | -5.4% | -5.8% |
| MIXED 64 P16 | 262,214–471,742 | 453,063–464,820 | -1.5% to +72.8% | 2/3 | +11.1% | +30.4% |
| MIXED 64 P32 | 731,128–767,158 | 721,520–750,222 | -2.2% to -1.3% | 0/3 | -5.7% | -11.5% |
| MIXED 64 P64 | 752,063–793,876 | 749,824–779,449 | -2.9% to -0.3% | 0/3 | +0.5% | +2.0% |
| SET 64 P1 | 47,850–51,914 | 49,196–49,850 | -5.2% to +3.5% | 1/3 | -2.2% | +0.0% |
| GET 1024 P16 | 290,818–307,977 | 303,750–344,593 | -0.4% to +18.5% | 2/3 | -26.2% | -25.6% |
| MIXED 1024 P1 | 46,108–46,977 | 47,833–50,401 | +1.8% to +7.6% | 3/3 | -6.6% | -9.5% |
| MIXED 1024 P16 | 309,564–381,917 | 348,370–378,867 | -5.0% to +12.5% | 2/3 | -0.8% | -2.6% |
| MIXED 1024 P32 | 374,997–407,626 | 403,097–419,742 | +3.0% to +8.3% | 3/3 | -42.7% | -40.5% |
| MIXED 1024 P64 | 494,455–506,002 | 471,049–504,113 | -4.7% to +1.8% | 1/3 | +19.1% | -3.5% |
| SET 1024 P64 | 505,310–523,775 | 512,825–526,096 | -1.7% to +2.6% | 2/3 | +4.8% | -1.2% |

### What reproduced

GET 1024 P16 improved in two of three pairs. Its median throughput
and operations per CPU second both rose 12.1%. P99 fell from 5.439 to
4.015 ms. Mixed 1024 P32 improved in every pair. Mixed P1 improved
at both sizes across all pairs. SET 64 P1 changed by -0.7% with a
flat P99.9. The quick P1 decline did not reproduce at that magnitude.

The results do not establish uniform improvement. Mixed 64 P32 and
P64 lost throughput in all pairs. Mixed 64 P16 had a low baseline
outlier of 262,214 ops/s and a 30.4% increase in median P99.9.
Mixed 1024 P64 lost two of three throughput pairs despite a higher
median and showed a 19.1% P99 increase. A few trials cannot separate
all scheduling effects. The mixed gains cannot be attributed solely
to reuse given the small mixed allocation delta.

Median sampled peak RSS increased by at most 0.46 MiB (GET 1024 P16).
For context only, comparing candidate mixed RSS with the prior Redis
medians at matching depths gives median savings of 52.0% and 37.8%
for 64 and 1024 bytes. These are ratios across different runs, exclude
P4 and include a high historical Redis P64 RSS. No new Redis run or
claim of a verified 30% advantage. Repeat on controlled Linux.

## Profiles outside the timing matrix

Heaptrack 1.5.0 counted whole-process calls including reallocations,
startup, 10,000 preload SETs, 64,000 fixed operations without warmup and
shutdown. Peak heap uses decimal MB. Valgrind 3.26.0 trace-malloc separately
counted realloc calls with one preload on a different socket and 256
operations on a single test connection. No direct comparison of absolute
counts across profilers. The invalid wrapper-only trace was discarded and
replaced with direct server instrumentation.

| Load | Heap calls before / after | Peak MB before / after | Realloc before / after |
|---|---:|---:|---:|
| GET 64 P16 | 421730 / 421605 | 3.25 / 3.24 | 124 / 122 |
| GET 1024 P16 | 614685 / 422740 | 13.29 / 13.30 | 636 / 124 |
| GET 4096 P16 | 618618 / 426537 | 43.99 / 44.21 | 637 / 125 |
| GET 65536 P1 | — | — | 642 / 130 |
| Mixed 1024 P16 | 469854 / 468291 | 13.79 / 13.72 | — |
| SET 1024 P64 | 613167 / 613162 | 13.00 / 13.00 | 161 / 161 |

Heaptrack reported 26.67 kB outstanding at exit in all ten runs.
This does not by itself establish a leak. The locked encoder probe
measured transient/retained capacity at a 1 KiB read window. For 64 B it
changed from 138/138 to 76/76, for 1024 B from 2062/0 to 1036/1036,
for 4096 B from 8206/0 to 4108/4108 and for 64 KiB from 131088/0
to 65548/0. Capacity can vary with prior operations and library version.

In three alternating pairs with 256 simultaneous clients and 1 MiB
storage, median growth over startup after PING was 6.64 KiB per client
on both builds. After 4 KiB GETs it was 14.83 vs 19.86 KiB. After
512 KiB GETs and an idle wait it was 18.89 vs 23.92 KiB. These amortized
RSS figures include shared storage and allocator pages. They expose a
real residency cost despite zero retained oversized encoder capacity.
An over-budget SET failed as expected. With eight stalled clients the
others made progress. Reset restored admission and the trailing write
was absent in every run.

## SET 1024 P64 follow-up

The historical P99 and P99.9 were 65.023 and 81.919 ms. The first two
confirmation pairs raised P99, prompting three more alternating pairs
under the same conditions. They are kept separate from Phase B.

| Load, bytes, depth | Build | ops/s | Δ | ops/CPU s | P50 | P95 | P99 | P99.9 | CPU % | RSS MiB |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| SET 1024 P64 | before | 502,372 | — | 502,298 | 0.119 | 43.007 | 67.071 | 93.183 | 96.7 | 16.64 |
| SET 1024 P64 | after | 488,321 | -2.8% | 488,405 | 0.119 | 43.519 | 69.631 | 105.471 | 96.7 | 16.78 |

| Load, bytes, depth | Before range | After range | Paired Δ range | Wins | Δ P99 | Δ P99.9 |
|---|---:|---:|---:|---:|---:|---:|
| SET 1024 P64 | 498,036–510,240 | 481,560–516,502 | -3.3% to +1.2% | 1/3 | +3.8% | +13.2% |

Across the six pairs, median client P99 went from 67.071 to 68.607 ms
and P99.9 from 89.343 to 86.783 ms. P99 increased in four of six SET pairs. P99.9 increased in three,
including two of the follow-ups. The additional pairs raised median
P99.9 by 13.2%. This does not establish tail preservation.
The five-byte OK reply was already reused. Perf 7.0.0 record at 499 Hz
sampled 365/425 user events before/after. Free accounted for 10.68/12.00%,
Shard::row_delta 9.59/9.65% and Decoder::decode 6.03/9.41%. Heaptrack
attributed 222,000 allocations on one bytes growth stack to the baseline
decoder. Sample shares do not establish absolute cost or tail causality.
Virtual counters, unresolved libc symbols and absent kernel stacks are
limitations. Across all 12 timed SET processes, server dispatch exceeded
1 ms only 17 times in 183,713,719 commands and never exceeded 10 ms, including warmup and preload.
Dispatch excludes decode, socket writes, scheduling before dispatch and
client-side waits. No causal link to reply allocation was established.

### Independent CPU check

In three more alternating perf stat GET 1024 P16 pairs (10,000 preload
SETs and 640,000 GETs, including startup and shutdown) the candidate
used fewer user instructions and CPU seconds in every pair. Median
instructions fell from 4.148 to 2.943 billion. Efficiency rose from
313,394 to 361,141 total commands per CPU second. A separate optimized
black_box encoder and recycle loop gave 130.81 vs 45.52 ns per 1024-byte
reply with 1 KiB reads and 41.80 vs 41.49 ns with 8 KiB reads, medians
of six alternating pairs after warmup. This isolates the read-window
dependency without estimating end-to-end performance.

## Local Security Review

Self-review of sensitive network buffering. Base, merge base and HEAD
are 4c3e029ad06fae24cb3ad7ac66991be7ac90bbda plus the uncommitted
working changes listed below. No staged changes or additional commits.
No confirmed security defect in the reviewed changes.

- Reviewed src/server.rs, src/server/tests.rs and scripts/check_transport.py.
  Traced src/resp2.rs frame and MGET bounds, src/security.rs per-frame
  AUTH and TLS setup, src/engine/tcp.rs permit lifetime and src/engine.rs
  cancellation before and after queue admission. Bulk reservation uses an
  already materialized bounded slice. No raw wire length is reserved here.
  No change to storage admission, queues, worker count or routing.
- The worker releases its local borrow before any await. An admitted remote
  command can survive disconnect. Dropping its receiver cannot replay it.
  The handler owns the encoder across a pending write. The batch owns its
  copy before recycling. An error exits the handler. Shutdown drops tasks
  and releases permits. A failed flush can leave the peer uncertain about
  already executed writes. Counters still measure successful flushes.
- Authorization precedes dispatch even after large replies. The encoder
  contains response data and fixed AUTH messages. No new credential copy,
  per-request logging, shared allocator or cross-session buffer reuse.
  Clearing length does not zero underlying bytes. Generic protocol buffers
  can contain sensitive data. Slow peers can pin a live response. The
  256-client test used TCP. Simultaneous slow TLS shutdown and hard cgroup
  exhaustion remain untested. A storage rejection is distinct from OS OOM.
- Reviewed README.md, ROADMAP.md, docs/architecture/MAP.md,
  docs/architecture/MEMORY.md and this new plan. No dependency, lockfile,
  container, workflow or security policy changes. Reviewed measurement
  scripts and synthetic evidence separately. Raw scanner output stays private.

## Recommendations for PERF-003

Measure time between socket readiness and service, per-connection gaps
between reads, write suspension and worker yields alongside per-client
histograms. Compare P16 and P64 with the same offered work and separate
generator hardware. Profile decoder argument ownership before considering
a change. Keep binary values independent of receive buffers. Repeat the
mixed 64-byte P16/32/64 and mixed 1024-byte P64 comparisons on isolated
Linux before accepting the tail or generalizing these numbers.

## Acceptance and progress

- [x] Verify the clean base, locked builds and binary digests.
- [x] Profile allocations and demonstrate a GET benefit. Run the full
  confirmation matrix, additional SET checks and large-object stress.
- [x] Test reuse, binary ordering, protocol boundaries, backpressure,
  cancellation, storage pressure, failed reauthentication and TLS.
- [x] Complete the local security self-review on working changes.
- [x] ./scripts/check-local.sh passed. Gitleaks 8.30.1 passed. cargo-deny
  0.22.3 reported no errors. The two existing warnings cover windows-link
  0.2.1 and 0.101.0 through windows-sys and Tokio, and an unmatched license
  exception. Locked dependencies and exceptions are unchanged. Format,
  architecture, Clippy, documentation links, whitespace, release smoke,
  TCP framing and transport checks passed. Workspace tests passed 117
  with one existing manual cleanup measurement ignored. The 39 binary tests
  include four new tests. Transport fixtures exercise AUTH, failed reauthentication, fresh authorization and binary replies on TCP and TLS 1.2/1.3.
- [x] python3 -B scripts/check_fuzz.py passed 20,000 ASan cases with
  nightly-2026-11-25 and cargo-fuzz 0.13.2. Container image and scanner
  control checks are outside this application-only change.
- [ ] Establish preservation of tail latency and high-depth small-value
  throughput. The current evidence is mixed.

## Handoff

Keep the uncommitted candidate for human review because the targeted
allocation and CPU savings are measurable. Overall acceptance remains
open. Do not infer parity with Redis or a production speedup. No ADR
change. No commit, push, PR or publication. Hosted Codex Code Review
and hosted Codex Security Review were each outside this local-only scope.
Repeat local gates and security review against any final task commit
before an authorized push.

Local measurement checkpoints live in ignored target/perf002. The separate
PERF-002 evidence archive includes raw timing data, per-run counters,
paired ranges, CPU and RSS samples, profiles, stress checks, the candidate
patch and reproduction scripts. The standalone HTML and CSV compare the
same binary digests.
