# ADR-008 — Network and cross-shard communication
Status: Accepted

## Decision
Each worker owns its connection-processing tasks and local shard. Route a binary key consistently by its hash to its owner worker. Process local keys directly; forward nonlocal requests through bounded channels and return results to the worker that owns the TCP connection. Preserve command effects and reply order on each connection, including pipelined requests. Restrict in-flight work and enforce backpressure.

## Open details
Choose connection accept/distribution strategy (simple acceptor vs per-worker listeners) after design and measurements. Select channels, message layout and batching strategy. Avoid uncontrolled copies and queue growth. Test remote paths, contention, slow clients, fragmented TCP frames and ordering. Multi-shard atomic commands require specification before implementation.
