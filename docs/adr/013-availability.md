# ADR-013 — Replication and high availability
Status: Deferred

Standalone first. Replication, failover, clustering, consistency, topology and migration need separate decisions and failure-mode tests. Do not implement them in V0.1. Revisit after the memory-only server is correct, stable and independently benchmarked.

## Operating modes

| Mode | Scope |
| --- | --- |
| Standalone (V0.1) | One instance, discovery off and no distributed communication. Preserve simplicity and the fastest local path. |
| Replicated (future) | Copies across instances for high availability, with initial synchronization, automatic failover and recovery. |
| Distributed (future) | Partition keys across nodes for horizontal scaling, replicate each partition and rebalance as topology changes. |

A distributed partition assigns responsibility across instances. A local
shard belongs to one worker inside an instance. Preserve the Rust and Tokio
shared-nothing model of [ADR-003](003-concurrency.md) in every mode.

The control plane would handle discovery, gossip, membership, topology,
ownership coordination and failover. The data plane would handle RESP,
cache operations, key routing, value replication, TTL, eviction and storage.
Keep control-plane locks, consensus and network coordination off the
standalone critical path. Disabled features must impose no material penalty.

## Finding and tracking peers

Use gossip as the research direction for decentralized membership. Study
[SWIM](https://www.cs.cornell.edu/projects/Quicksilver/public_pdfs/SWIM.pdf)
for an original design. Do not copy other systems' implementations.
Evaluate failure detection, joins and departures, suspected, unavailable
and maintenance states, topology updates, capacity and operational signals.
Treat suspicion as evidence to investigate. Gossip neither replicates values
nor establishes consensus or prevents split-brain. Never let it alone
transfer ownership or elect a primary.

Use headless Service DNS in Kubernetes and DNS or seed nodes on VMs,
bare metal, Docker and Podman. Discover continuously and reconnect
automatically. Separate logical member identity from IP addresses and
distinguish restart incarnations to reject stale announcements. Keep peer
discovery independent of client readiness so joining members can find peers
before serving traffic. Require explicit cluster bootstrap and check cluster
identity on join. Empty DNS answers during isolation must never silently
create a second cluster. Require no Kubernetes Operator, etcd, Consul or
external coordination service.

## Replication and recovery

Evaluate asynchronous replication first to limit foreground latency.
Acknowledging a write before propagation can lose that write if a lagging
replica takes over. Measure lag and budget CPU, memory and bandwidth under
[ADR-005](005-autotuning.md). Bound queues and define backpressure and
recovery when a slow member exhausts retained history.

Study full synchronization with an ordered catch-up stream, incremental
recovery from a known position and fallback to full synchronization on gaps.
Define ordering and idempotence across retries and restarts. Future decisions
must specify SET, DEL, conditional outcomes, TTL changes and eviction.
For example, replaying a conditional write against different state may
reverse its outcome. Reapplying a relative TTL may extend a key's life.
Local monotonic deadlines cannot be compared across machines. Define how
to account for transit time and clock uncertainty before enabling replication.

Keep replication independent of disk persistence. Evaluate synchronous
replication and quorum acknowledgments later, including their latency and
availability costs. Neither is approved here.

## Authority during failures

Study consensus algorithms such as [Raft](https://raft.github.io/raft.pdf)
without selecting one. Define primary election, quorum requirements,
terms or epochs, fencing and any necessary durable coordination state.
Specify which reads and writes may proceed during a network partition or
loss of quorum. Test that an isolated former primary cannot keep accepting
authoritative writes or reclaim ownership on return. Specify resynchronization
before readmission. Document consistency and availability trade-offs per
mode. Promise neither lossless failover nor strong consistency until defined,
implemented and verified.

## Partition placement and operations

Compare consistent hashing, rendezvous hashing and virtual partitions.
Evaluate capacity weighting, configurable replication factors, hot partition
detection and transparent versus client-aware routing. Study controlled
rebalancing with incremental transfers and explicit ownership cutover.
No placement or routing algorithm is selected.

For a future extension of [ADR-015](015-kubernetes.md), evaluate StatefulSet
identity, a headless Service for automatic DNS discovery, dedicated internal
cluster ports and authenticated, encrypted peer traffic under
[ADR-010](010-security.md). Assess PodDisruptionBudget, Pod anti-affinity
and topology spread constraints. Define safe rolling upgrades and coordinated
scale-up and scale-down that check replica health and transfer responsibility
before removal. Exclude these controls from the initial standalone chart.

## Evidence required

Inject member crashes, network partitions, quorum loss, delayed and duplicate
messages, topology changes and stale rejoins. Observe failover, replication
lag, acknowledged write loss, convergence and rebalancing with unequal CPU
and memory capacities. Use bounded [ADR-009](009-observability.md) metrics.
Compare throughput, P95 and P99 latency and resource use against a matched
standalone baseline under [ADR-011](011-testing.md), including a run with
distributed features disabled.
