# ADR-013 — Active-Active Replication & High Availability
Status: Deferred

Standalone first. Replication, clustering, consistency, topology and migration need separate decisions and failure-mode tests. Do not implement them in V0.1. Revisit after the memory-only server is correct, stable and independently benchmarked.

## Operating modes

| Mode | Scope |
| --- | --- |
| Standalone (V0.1) | One instance, discovery off and no distributed communication. Preserve simplicity and the fastest local path. |
| Replicated Active-Active (future) | Full dataset on equivalent members. Every eligible member can read and write. |
| Distributed Active-Active (future) | Partition keys across nodes for horizontal scaling, allow reads and writes on responsible members with configurable replication per partition and rebalance as topology changes. |

A distributed partition assigns responsibility across instances. A local
shard belongs to one worker inside an instance. Preserve the Rust and Tokio
shared-nothing model of [ADR-003](003-concurrency.md) in every mode.

The control plane would handle discovery, gossip, membership, topology,
ownership coordination and draining. The data plane would handle RESP,
cache operations, key routing, value replication, TTL, eviction and storage.
Keep control-plane locks, consensus and network coordination off the
standalone critical path. Disabled features must impose no material penalty.

Prefer leaderless Active-Active for replication. There is no primary,
secondary or election. During a network partition eligible members may
continue serving within their resource and admission limits. This favors
availability and eventual consistency. Reads may be stale across instances,
with no global read-after-write guarantee. Concurrent writes can conflict.
Convergence depends on restored communication, successful synchronization
and sufficient retained metadata.

## Finding and tracking peers

Use gossip as the research direction for decentralized membership. Study
[SWIM](https://www.cs.cornell.edu/projects/Quicksilver/public_pdfs/SWIM.pdf)
for an original design. Do not copy other systems' implementations.
Evaluate failure detection, joins, departures, suspicion, unavailability,
maintenance, draining, node capabilities, topology and capacity signals.
Treat suspicion as evidence to investigate. Gossip neither replicates values
nor establishes consensus or prevents split-brain. Never let it alone
transfer ownership between members.

Use headless Service DNS in Kubernetes and DNS or seed nodes on VMs,
bare metal, Docker and Podman. Discover continuously and reconnect
automatically. Separate logical member identity from IP addresses and
distinguish restart incarnations to reject stale announcements. Keep peer
discovery independent of client readiness so joining members can find peers
before serving traffic. Require explicit cluster bootstrap and check cluster
identity on join. Empty DNS answers during isolation must never silently
create a second cluster. Require no Kubernetes Operator, Sentinel, etcd, Consul or
external coordination service.

## Replication and recovery

Evaluate asynchronous propagation first. Losing the only member holding an
acknowledged mutation can lose that write. Replication is independent of
[optional persistence](012-hybrid-storage.md). Compare synchronous or quorum
acknowledgments later for their latency and availability costs.

Evaluate one dedicated Sync Worker per instance. Storage owners publish
local changes through bounded channels. The Sync Worker batches outbound
mutations, manages replication queues, monitors lag, reconnects and sends
incoming changes back through bounded channels to the owning workers.
Only the owner can inspect or modify its shard, including during repair.
Budget the worker, queued bytes, operations, waiting producers and snapshot
buffers within effective CPU, memory and descriptor limits unde
[ADR-005](005-autotuning.md). Throttle repair traffic and apply backpressure
before admission when replication capacity runs out.

Compare incremental replay from a verified position with full synchronization
plus ordered catch-up. Use periodic anti-entropy to detect divergence.
Bound history and tombstones by age and bytes. Define safe reclamation
criteria and retention limits before enabling writes. If coverage is lost,
exclude stale members from serving and propagating old state. Rebuild from
a validated snapshot and catch up before readmission. If no safe source
exists, block rejoin pending explicit recovery.

## Conflicts and command semantics

Prototype versioned values, last write wins (LWW), hybrid logical clocks
(HLC) and deterministic tie-breaking. Avoid physical timestamps alone.
Test clock skew, restart identity, delayed members, duplicate detection,
idempotent mutations and out-of-order delivery. Defer algorithm and metadata
format selection until prototypes and benchmarks cover these cases.

Specify the following before enabling each operation. Restrict unsupported
guarantees explicitly in replicated and distributed modes.

| Operation | Question to resolve |
| --- | --- |
| GET / SET | Which version is visible, when is a write acknowledged and how does replacement affect expiry? |
| SET NX / SET XX | Which member checks presence and how is the outcome propagated without rechecking a different state? |
| DEL | How does an explicit invalidation suppress older updates through repair and tombstone reclamation? |
| TTL / EXPIRE / PERSIST | How do deadlines, immediate deletion and deadline removal interact with concurrent replacement? |
| Eviction | How can a local capacity miss be refilled without broadcasting a delete or reviving an expired or deleted version? |

Two isolated members could both accept SET NX for an absent key. Conditional
operations have no global atomicity guarantee. Do not use Active-Active as
a distributed lock. Preserve [logical expiration](006-expiration.md) without
comparing local monotonic clocks across machines or restarting relative TTLs
on replay. Account for transit time and uncertainty. Distinguish explicit
deletion and expiry from [local eviction](007-eviction.md).

## Partition placement and operations

Compare consistent hashing, rendezvous hashing and virtual partitions.
Evaluate capacity weighting, configurable replication factors, hot partition
detection and transparent versus client-aware routing. Study controlled
rebalancing with incremental transfers and explicit ownership cutover.
Version the topology. Specify how to validate a transfer, fence obsolete
owners and recover interrupted migrations before changing responsibility.
Gossip can disseminate a map but cannot authorize cutover. Distributed
coordination remains open. Neither Raft nor another consensus protocol is
approved. The [Gateway](017-gateway.md) consumes the resulting map.

For a future extension of [ADR-015](015-kubernetes.md), evaluate StatefulSet
identity, a headless Service for automatic DNS discovery, dedicated internal
cluster ports and authenticated, encrypted peer traffic under
[ADR-010](010-security.md). Assess PodDisruptionBudget, Pod anti-affinity
and topology spread constraints. Define safe rolling upgrades and coordinated
scale-up and scale-down that check replica health and transfer responsibility
before removal. Exclude these controls from the initial standalone chart.

## Evidence required

Inject member crashes, network partitions, concurrent conflicting writes, delayed and duplicate
messages, topology changes and stale rejoins. Observe availability, replication
lag, acknowledged write loss, convergence and rebalancing with unequal CPU
and memory capacities. Use bounded [ADR-009](009-observability.md) metrics.
Compare throughput, P95 and P99 latency and resource use against a matched
standalone baseline under [ADR-011](011-testing.md), including a run with
distributed features disabled.
