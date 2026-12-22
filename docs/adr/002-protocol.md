# ADR-002 — Binary key-value and RESP
Status: Accepted

## Decision
Implement a documented subset of RESP2 for use with existing Redis/Valkey clients. Keys and values are arbitrary binary bytes; do not interpret application formats.

First vertical slice: PING, SET, GET, DEL, EXISTS. Next: EXPIRE, TTL, PTTL, PERSIST, SET EX/PX, SET NX/XX, MGET and MSET. Support pipelining with ordered effects and replies. AUTH and any necessary client handshake commands are scoped separately. No claim of full Redis compatibility.

## Open details
Validate command arity, null/error replies, expiration and overwrite semantics against the public protocol and command specifications. Multi-key commands (including DEL/EXISTS for multiple keys) must not silently violate their documented semantics across shards. Decide coordinated execution before claiming MSET compatibility. RESP3 and other specialized features are deferred.
