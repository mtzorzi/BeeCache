# ADR-010 — Security
Status: Accepted

## Decision

Bind to loopback by default and require explicit configuration for external
exposure. Provide no default password. Support AUTH from an environment
variable or secret file and optional native TLS via rustls/tokio-rustls.
Configure authentication and transport encryption independently.

### RESP2 client traffic

Native TLS is optional in every environment. On a private network, including
production, the administrator may choose plaintext RESP2 with or without
AUTH, even when no other layer encrypts the connection. The administrator
is responsible for assessing the network, restricting client access and
accepting the risk of interception or modification.

Recommend TLS or a trusted encrypted transport even on private networks.
AUTH alone sends the password in cleartext. Anyone able to observe the
traffic can read and reuse that password and see keys and values.
For traffic over public or untrusted networks, require TLS or a trusted
encrypted transport. When native TLS is enabled, reject plaintext on that
listener. Never fall back to plaintext on configuration or handshake failure.

This decision applies to client connections. It leaves management access
and the separate encryption requirements for future cluster peers unchanged.
See [ADR-015](015-kubernetes.md) for the planned deployment contract.

### Other safeguards

Run containers as non-root. Bound requests, connections and pipelines.
Reject malformed input safely. Never include credentials or payloads in
logs. Defer ACL/RBAC, mTLS and other advanced authorization beyond V0.1.

## Consequences

Test AUTH and TLS independently and together, including failed authentication,
invalid TLS configuration and plaintext rejection on a TLS listener. Verify
loopback defaults and resource limits. Use established cryptographic libraries.
