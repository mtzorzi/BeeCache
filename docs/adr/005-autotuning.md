# ADR-005 — Resource-aware memory and connection autotuning
Status: Accepted

## Decision
Zero-config by default, configurable when needed. Detect effective CPU, memory and OS connection resources on startup on host/VM, containers and Kubernetes. Support Linux cgroups v1/v2, CPU affinity/cpuset and quota, and effective hierarchical limits. A Kubernetes Downward API integration may expose actual requests without cluster API access or RBAC; requests are not hard limits and are not guaranteed to be visible from cgroups alone.

Use effective limits where present; requests can guide sizing when no corresponding limit exists. If container resources are unbounded and unknown, choose conservative defaults rather than assume ownership of the whole node. On a dedicated host or VM, consider memory headroom and available CPU. Default target: 75% of effective memory for the BeeCache process, configurable in the intended 70–80% range and explicitly overridable with safe validation. Budget for buffers, index, runtime, metadata, allocator overhead and other memory; the data payload budget is smaller. This is a target, not an absolute RSS guarantee.

Derive workers from available CPU at startup. Partition the initial data budget among shards; keep coordination out of the hot path. Adjust memory admission under pressure; do not dynamically change worker count or redistribute shards in V0.1.

Derive connection capacity from OS descriptor limits (with a reserved margin), memory budgets and safety ceilings. Bound queues, request size, pipeline depth, and buffer growth. Grow application read/write buffers on demand, set appropriate socket options, tune backlog within OS limits, and apply backpressure to slow clients/saturated workers. Avoid changing global OS settings or requiring administrative privileges.

## Configuration
TOML, environment variables and CLI; precedence CLI > environment > TOML > defaults. Names such as workers=auto, max_memory=auto, max_connections=auto and memory_target_percent are provisional configuration syntax. CLI overrides must not silently exceed hard resource limits.

### Storage size syntax

For `BEECACHE_STORAGE_BYTES`, accept a nonnegative decimal integer with
an optional leading plus and an optional adjacent ASCII suffix. A bare
number or B means bytes. K, M, G and T multiply by 1024 raised to powers
one through four. Each prefix also accepts B or iB, ignoring case.
For example, `1G`, `1Gb` and `1GiB` mean 1,073,741,824 bytes. This convention
keeps existing byte counts valid and makes common binary budgets concise.
Use explicit IEC suffixes in contexts where decimal units or bits might
otherwise be expected.

Convert once at startup using checked integer arithmetic. Reject fractions,
whitespace, unknown suffixes, overflow and budgets below the minimum for
all shards. Only absence selects the default. Apply the existing per-shard
split after conversion. This setting covers storage within the process
budget. Keep Rust API arguments and [Kubernetes resource inputs](015-kubernetes.md)
in bytes. The suffix convention does not change Kubernetes quantity syntax.

## Open details
Exact fractional CPU rounding, cgroup discovery on varied hosts, memory accounting, connection cost model, adaptive buffer thresholds, default safety limits and pressure monitoring need tests and benchmarks. Log effective values and their sources. Do not promise immunity to OOMs. Respect container memory.current and actual headroom.
