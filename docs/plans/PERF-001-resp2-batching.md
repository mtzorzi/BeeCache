# PERF-001 — RESP2 pipeline response batching

Status: review

## Goal and boundaries

Test whether per-reply writes contribute to the pipeline cost. Base and
uncommitted candidate parent are c5cdf146225a3f36621e0aee46316e2f5fd72df6.
The original checkout at 3c1579c retains its separate roadmap correction.
Initial locked workspace tests passed (107 passed, one ignored).
Scope excludes PERF-002, parser, storage, routing and dependency changes.
No commit, push or publication authorized.

## Decisions

- [ADR-003](../adr/003-concurrency.md) and [ADR-008](../adr/008-networking.md).
  [Dispatch](../../src/server.rs) still awaits one command at a time. A local
  borrow ends within the session method. If the next operation returns Pending,
  flush earlier replies before awaiting the pinned operation again. This
  preserves admission and avoids replay. Exclude that write from dispatch time.
- [ADR-005](../adr/005-autotuning.md). One lazy buffer per connection,
  capped at 8192 encoded bytes or 32 replies. Check elapsed time at command
  boundaries and flush at 100 microseconds, yielding if input remains.
  This is a cooperative processing budget. One decode or operation can
  overrun it. There is no fill timer or guarantee on network delivery time.
  Keep one reusable encoder so the next reply's exact length is known
  before copying it. Send large replies alone. The extra copy trades bounded
  memory and user CPU for fewer writes. See [memory](../architecture/MEMORY.md).
- [ADR-002](../adr/002-protocol.md) and [ADR-010](../adr/010-security.md).
  Flush before reading, including partial frames. Send earlier replies before
  terminal errors. OOM and command errors stay ordered and recoverable.
  Keep AUTH and access denials on the direct path with the existing deadline.
  TCP and TLS both use write_all followed by flush. A failed write stops
  dispatch. Completed effects and an admitted remote command can survive
  disconnect. A client may lose acknowledgement of multiple effects.
  Sent bytes count successful flushes, so an incomplete batch may undercount
  bytes actually seen by the peer.
- Rollback is confined to reverting this response handling and its tests
  and docs. No format or state migration is needed.

## Measurement protocol

Preliminary [ADR-011](../adr/011-testing.md) development runs only.
Ubuntu 26.04.1 on WSL2 6.18.58.1-microsoft-standard-WSL2, Intel i7-9750H,
6 cores / 12 logical CPUs, 7860 MiB guest RAM, no cgroup CPU or memory cap.
Rust 1.100.1, locked release builds. memtier_benchmark 2.6.2 on the same
guest via loopback. One worker on logical CPU 2, generator on 4,6,8,10.
Default noeviction, tick 10 ms, 8 KiB read ceiling, no TLS, AUTH or persistence.
The 75% process target varies with available RAM. Explicit storage, connection
and queue limits were identical. No Redis run or cross-product conclusion.

For each trial start a fresh process with no inherited BEECACHE variables.
Read both port-zero addresses from the listening event. Run the following
with the actual RESP port and selected executable, depth and SET:GET ratio.

```sh
cargo build --release --locked
BEECACHE_PORT=0 BEECACHE_MANAGEMENT_ADDR=127.0.0.1:0 taskset -c 2 "$binary" \
  --storage-bytes=64M --workers=1 --max-connections=96 --queue-capacity=128

load() {
  taskset -c 4,6,8,10 memtier_benchmark -s 127.0.0.1 -p "$port" -P redis \
    -d 64 --key-minimum=1 --key-maximum=10000 --distinct-client-seed \
    --hide-histogram --print-percentiles=50,95,99,99.9 "$@"
}
load -t 1 -c 1 --ratio=1:0 --key-pattern=S:S --pipeline=32 --requests=10000
load -t 4 -c 16 --ratio="$ratio" --key-pattern=R:R --pipeline="$p" --requests=1000
load -t 4 -c 16 --ratio="$ratio" --key-pattern=R:R --pipeline="$p" \
  --test-time=3 --json-out-file="$result"
```

Use the default fixed seeds and ratios 0:1, 1:0 and 1:4 (80% GET).
Use redis mode for RESP2 without HELLO. Shuffle the Cartesian product of
those ratios and depths 1/4/16/32/64 with Python Random(round), rounds 1–3.
Run the baseline block first, then repeat the order on the candidate.
Short samples, sequential blocks, host contention, randomized shard hashing,
virtual CPU scheduling and shared load generation limit generalization.
An independent generator and interleaved longer trials on controlled Linux
are required for release claims.

Use medians of three independent totals per cell, including per-run
latency percentiles in milliseconds (no pooled histogram). CPU is BeeCache
user plus system ticks from /proc/PID/stat over wall time around the timed
memtier process, 100% = one logical CPU. RSS is the maximum resident page
count sampled every 10 ms in that window, converted to MiB. Short peaks
can escape sampling. Verify zero misses and connection errors, reconcile
all three phases' counts against the published server counters and require
zero server errors before SIGTERM and clean exit.

## Median results

| Load | P | Binary | ops/s | Δ ops/s | P50 | P95 | P99 | P99.9 | CPU % | RSS MiB | Errors |
|---|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| GET | 1 | before | 54,647 | — | 1.143 | 1.591 | 1.903 | 2.239 | 74.8 | 7.47 | 0 |
| GET | 1 | after | 57,828 | +5.8% | 1.111 | 1.487 | 1.719 | 2.079 | 74.8 | 7.71 | 0 |
| GET | 4 | before | 104,619 | — | 2.351 | 3.343 | 4.255 | 5.823 | 74.9 | 7.45 | 0 |
| GET | 4 | after | 171,351 | +63.8% | 1.503 | 1.759 | 1.927 | 2.335 | 74.8 | 7.64 | 0 |
| GET | 16 | before | 153,786 | — | 6.111 | 7.999 | 12.031 | 14.975 | 74.9 | 7.48 | 0 |
| GET | 16 | after | 494,543 | +221.6% | 2.047 | 2.351 | 2.975 | 3.695 | 74.9 | 7.77 | 0 |
| GET | 32 | before | 182,158 | — | 11.135 | 12.543 | 14.783 | 17.407 | 74.9 | 7.60 | 0 |
| GET | 32 | after | 649,556 | +256.6% | 3.135 | 3.727 | 4.223 | 5.279 | 74.8 | 7.83 | 0 |
| GET | 64 | before | 199,256 | — | 20.351 | 23.551 | 28.287 | 30.975 | 75.2 | 7.55 | 0 |
| GET | 64 | after | 868,558 | +335.9% | 4.511 | 9.087 | 10.495 | 12.671 | 74.9 | 7.89 | 0 |
| SET | 1 | before | 56,567 | — | 1.127 | 1.511 | 1.831 | 2.287 | 74.6 | 6.91 | 0 |
| SET | 1 | after | 47,825 | -15.5% | 1.351 | 1.623 | 1.751 | 2.023 | 74.4 | 7.14 | 0 |
| SET | 4 | before | 111,742 | — | 2.223 | 2.991 | 3.535 | 4.319 | 74.5 | 6.97 | 0 |
| SET | 4 | after | 154,760 | +38.5% | 1.671 | 1.895 | 2.047 | 2.479 | 74.7 | 7.10 | 0 |
| SET | 16 | before | 155,261 | — | 6.527 | 7.295 | 9.023 | 11.135 | 74.6 | 7.10 | 0 |
| SET | 16 | after | 419,384 | +170.1% | 2.431 | 3.087 | 4.127 | 5.119 | 74.6 | 7.05 | 0 |
| SET | 32 | before | 174,721 | — | 11.455 | 14.207 | 16.639 | 19.199 | 75.0 | 7.23 | 0 |
| SET | 32 | after | 675,735 | +286.8% | 2.975 | 3.455 | 4.127 | 6.047 | 74.7 | 7.31 | 0 |
| SET | 64 | before | 186,475 | — | 21.247 | 27.519 | 31.231 | 49.151 | 75.2 | 7.59 | 0 |
| SET | 64 | after | 731,957 | +292.5% | 5.887 | 10.879 | 14.207 | 19.967 | 74.8 | 7.54 | 0 |
| mix | 1 | before | 50,570 | — | 1.271 | 1.679 | 1.967 | 2.271 | 74.7 | 7.25 | 0 |
| mix | 1 | after | 52,246 | +3.3% | 1.223 | 1.559 | 1.839 | 2.255 | 74.9 | 7.46 | 0 |
| mix | 4 | before | 108,603 | — | 2.351 | 2.847 | 3.263 | 3.711 | 74.6 | 7.29 | 0 |
| mix | 4 | after | 158,013 | +45.5% | 1.607 | 2.031 | 2.447 | 3.183 | 74.6 | 7.47 | 0 |
| mix | 16 | before | 154,908 | — | 6.463 | 7.551 | 9.087 | 10.879 | 74.7 | 7.35 | 0 |
| mix | 16 | after | 433,472 | +179.8% | 2.319 | 3.023 | 3.823 | 4.479 | 74.8 | 7.58 | 0 |
| mix | 32 | before | 172,300 | — | 11.391 | 15.487 | 17.919 | 20.351 | 74.9 | 7.42 | 0 |
| mix | 32 | after | 699,756 | +306.1% | 2.703 | 4.015 | 5.087 | 6.015 | 74.9 | 7.58 | 0 |
| mix | 64 | before | 185,395 | — | 21.759 | 26.111 | 31.103 | 48.127 | 75.2 | 7.72 | 0 |
| mix | 64 | after | 696,812 | +275.9% | 6.271 | 10.751 | 14.719 | 19.967 | 74.8 | 7.89 | 0 |

## Interpretation

All 90 primary trials completed, covering 77,302,266 timed operations.
At P16 the 80/20 mix went from 154,908 to 433,472 ops/s (2.80x)
and P99 from 9.087 to 3.823 ms. Every P4–P64 cell improved in median
throughput and P99. Larger pipelines still have costs. Mixed P64
delivered slightly fewer ops/s than P32 with nearly three times the P99.
The largest change in median peak RSS was +0.344 MiB (GET P64).
A fixed 64-connection workload does not test the 1024-session ceiling.
The extra batch allocation is lazy, but retained until disconnect.

P1 deserves separate scrutiny. GET and mixed throughput changed by
+5.8% and +3.3%. SET fell 15.5% and P50 rose from 1.127 to 1.351 ms.
Baseline SET alone ranged from 46,455 to 58,775 ops/s across three trials.
The original observations remain in the table.

A follow-up kept the same protocol and ran six separate SET P1 pairs,
alternating which binary ran first. Median throughput was 49,121 before
and 50,747 after (+3.3%). Paired changes ranged from −9.5% to +16.8%.
The initial decline did not reproduce consistently. Neither a P1 speedup
nor equivalence is established. Repeat longer interleaved trials on Linux
before release. These twelve runs are excluded from the primary matrix.

| SET P1 follow-up | ops/s | P50 | P95 | P99 | P99.9 | CPU % | RSS MiB | Errors |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| before | 49,121 | 1.279 | 1.627 | 1.899 | 2.407 | 74.6 | 6.92 | 0 |
| after | 50,747 | 1.275 | 1.567 | 1.787 | 2.095 | 74.7 | 7.00 | 0 |

## Separate profiles

These are single diagnostic passes outside the latency matrix. Start the
same binary with the same CPU affinity and arguments. Include startup,
10,000 sequential preload SETs at P32 and shutdown. Replace the warmup
and timed run with one P16 1:4 run across 64 clients. Use 1,000 requests
per client for strace and heaptrack, 10,000 for each perf run.

| Tool and signal | Before | After |
|---|---:|---:|
| strace 6.19 -f -c, sendto calls | 74,001 | 4,697 |
| recvfrom calls (including 66 errors each) | 4,413 | 4,413 |
| heaptrack 1.5.0, calls to allocation functions | 466,397 | 466,705 |
| Peak heap, decimal MB | 3.00 | 3.14 |
| perf 7.0.14 stat, user / system seconds | 0.950 / 3.028 | 0.476 / 0.520 |
| User cycles / instructions, billions | 3.040 / 2.972 | 1.790 / 2.951 |
| perf record -F 499 -e cpu-clock:u, samples | 516 | 230 |

The 93.7% reduction in sendto calls and lower system time support
the write-amortization hypothesis. Counts include process overhead.
No individual flush-to-syscall mapping or exclusive cause is implied.
The initial /proc I/O write counter missed TCP sends and was discarded.
perf report showed Decoder::decode at 6.4% then 13.5% of sampled user CPU
and Shard::get_at at 6.6% then 5.2%. Relative samples do not measure
absolute function time. Kernel stacks were outside the user-mode profile,
some libc symbols were unresolved, /proc/schedstat was unavailable and
virtual counters are approximate. heaptrack still showed decoder allocations.
It reported 26.67 kB outstanding on exit in both runs, which alone cannot
establish a leak. Tracing perturbs scheduling. No profiler ran during the
primary matrix. Tools were extracted into local scratch space only.

## Binary identity

- Before SHA-256 `1d319c3675428c2a89a8371fa0ab87f5f750fd17d98b43e3a050d857b589b54c`
- After SHA-256 `bb861c80ddc8649b0ea771b8601045b8d0e464bfd99673460081ea2e16ee06d2`

## Acceptance and progress

- [x] Compare 45 trials per binary, including all workloads and depths.
- [x] Run 21 focused [server tests](../../src/server/tests.rs), including six new tests.
  Cover 1024 GETs on both routes, malformed and truncated tails after valid
  replies, an incomplete next frame without EOF, independent time/count/byte
  boundaries, an owner that cannot finish until earlier replies arrive, and
  a one-byte duplex stream that blocks and then disconnects.
- [x] Exercise a slow TCP reader in a separate release check. Request 128 GETs
  of a 512 KiB value and a trailing SET on one worker with two permits.
  Another client completed 100 GET/PING exchanges. After TCP reset, a fresh
  client acquired capacity. The trailing SET was still absent.
- [x] Run ./scripts/check-local.sh under Ubuntu. Gitleaks 8.30.1 passed.
  cargo-deny 0.22.3 had zero errors, one duplicate-version warning
  (windows-link 0.2.1 and 0.101.0 via Tokio and windows-sys) and one
  unmatched license exception. Manifests and locks are unchanged.
  Documentation, format, Clippy, architecture, whitespace, release build,
  smoke, parser and transport checks passed. Workspace tests passed 113,
  with one existing manual cleanup measurement ignored.
- [x] Run python3 -B scripts/check_fuzz.py. All 20,000 ASan cases passed
  with nightly-2026-11-25 and cargo-fuzz 0.13.2. The container image gate
  and synthetic scanner controls do not apply to these application changes.

## Local Security Review

Self-review of sensitive network buffering at the base SHA above plus the
uncommitted files listed below. No confirmed security defect found in the
reviewed changes. Checked local and remote admission, no shard borrow across
await, bounded reply memory, per-frame authorization, TLS flushes, write
failure, dropped receivers, listener permit lifetime and shutdown. No new
locks, unsafe code, dependencies or credentials. The tests cover password
isolation, failed reauthentication between pipelines, TLS 1.2/1.3 and
framing failures. Residual gaps include sustained pressure across many
slow TLS sessions and simultaneous shutdown with partially flushed TLS
records. A successful flush does not guarantee peer receipt.

## Handoff

- src/server.rs implements response batching. src/server/tests.rs and
  scripts/check_transport.py exercise ordering, bounds and access control.
- README.md, docs/architecture/MAP.md and docs/architecture/MEMORY.md
  describe the new behavior. This plan records PERF-001 evidence.
- Retain the local candidate for review. The P4–P64 results and syscall
  counts support batching here. Check P1 and tails on dedicated hardware
  before public claims. No ADR change.
- No commit, push or PR. Hosted Codex Code Review and Codex Security Review
  have not been requested. Verify this review and both local gates on the
  final task commit before any authorized push.
