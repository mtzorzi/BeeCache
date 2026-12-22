# ADR-000 — Open source and licensing
Status: Accepted

## Decision
BeeCache is fully open source under GPL-3.0-only. There is no open-core or proprietary runtime component, paid feature tier, activation, mandatory external telemetry, or mandatory managed service.

Build and runtime dependencies must be open source and GPL-compatible. Audit direct and transitive dependencies, verify license and source provenance, preserve copyright notices and provide corresponding source for distributed binaries according to the license. Use cargo-deny in CI when the workspace exists.

Windows, GitHub and Codex are optional development tools, not product requirements. Local builds and tests must work without those services.

## Consequences
Use public specifications and research papers; implement original code. Do not copy code from source-available products. Review any reuse of open-source code and its obligations before adoption. See [prior art](../research/PRIOR_ART.md). GPLv3 is not AGPLv3; do not claim mere network use creates the same source-disclosure obligations as AGPL.
