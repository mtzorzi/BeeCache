# Task 017 — Password authentication and optional native TLS

Status: review

## Goal and boundaries

Clean 7868c04, 104 baseline passes, one ignored measurement. Follow
[ADR-010](../adr/010-security.md), ADR-000, 002, 003, 005, 008, 009 and 015.
Protect RESP2 only. Keep loopback. Exclude ACLs, mTLS, HTTP changes,
live reload and publication.

## Decisions

Use one per-connection gate before command dispatch. Keep plain loopback
as the default. A configured TLS listener accepts only TLS. Load once
before binding and reject partial configuration. Apply bounded timeouts
to handshakes and initial authentication. Preserve connection permits.
Restart to rotate credentials or roll back. A restart loses volatile data.

## Acceptance and progress

- [x] Exercise both AUTH forms, failure, isolation and pipeline ordering.
- [x] Verify certificate validation, downgrade rejection and invalid startup.
- [x] Check redaction, licensing, local gates and security review.

## License review

[ADR-000](../adr/000-open-source.md) requires GPL-3.0-only compatibility.
The [GNU compatibility guide](https://www.gnu.org/licenses/quick-guide-gplv3.pdf)
covers the permissive terms below. The default license list remains unchanged.
[Policy](../../deny.toml) scopes additional choices to the reviewed versions.

| Locked dependency | Additional choices and release obligations |
| --- | --- |
| aws-lc-rs 1.20.0, rustls-webpki 0.103.17, untrusted 0.9.0 | ISC. Preserve copyright, permission and warranty notices. |
| subtle 2.6.1 | BSD-3-Clause. Retain notices and disclaimer, respect non-endorsement. |
| dunce 1.0.5 | Apache-2.0. Include license, applicable notices and modification statements. |
| aws-lc-sys 0.48.0 | ISC, Apache-2.0, BSD-3-Clause and existing MIT. Preserve the complete upstream LICENSE and bundled aws-lc/LICENSE including third-party notices. |

Use MIT where offered for remaining runtime and build dependencies.
Preserve all required attribution with source and binary distributions.
Recheck on upgrades. No advisory suppression or new source registry.
The rustls release deprecates the ring provider. Use its supported AWS-LC
provider locally without cloud services. TLS 1.2 and 1.3 share the same
listener. See the [AUTH reference](https://redis.io/docs/latest/commands/auth/)
for command syntax. Only the default user is supported.

## Handoff

[Transport checks](../../scripts/check_transport.py) generate short-lived
loopback identities outside the workspace. Test trust and hostname failures,
invalid startup, isolation and ordered reauthentication. Manual stalled-client
checks confirmed permit recovery after five and ten seconds. No live cluster
test. No certificate reload, credential rate limiting or HTTP authentication.


Await approval of the implementation and dependency policy before commit.
