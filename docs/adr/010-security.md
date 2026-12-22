# ADR-010 — Security
Status: Accepted

## Decision
Simple and secure by default: localhost bind, explicit external exposure, no default password, configurable password-based AUTH sourced from an environment variable or secret file, optional native TLS via rustls/tokio-rustls, safe parsing, bounded request size and connections/pipelines, non-root containers.

AUTH without encryption does not protect credentials against network interception. Use TLS or an explicitly trusted encrypted transport for network deployment. Reject malformed input safely. Never include credentials or payloads in logs. Do not implement ACL/RBAC, mTLS or other advanced authorization in V0.1; revisit as needed.

## Consequences
Test authentication and TLS failure cases; validate safe defaults and limits. No custom cryptography. Avoid unsafe defaults for external listeners.
