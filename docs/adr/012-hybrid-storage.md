# ADR-012 — Hybrid RAM/SSD and persistence
Status: Deferred (direction accepted; implementation not decided)

Future direction: optional hot values in RAM, with an in-memory key/index and logical disk location (segment ID, offset, length, etc.) for values on SSD/NVMe. Keep memory-only mode. Distinguish transparent disk-tier spill from durable persistence; spilling does not guarantee crash recovery. When revisiting, evaluate data and metadata formats, durability guarantees, recovery, invalidation, compaction, checksums, asynchronous I/O, flash wear, TTL recovery and memory limits. Compare with established open-source implementations and public research. No disk storage implementation in V0.1.
