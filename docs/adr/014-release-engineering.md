# ADR-014 — Release Engineering & OCI Distribution
Status: Accepted

## Context

A successful local release build or CI smoke test establishes that a revision
can run. Consumers also need to identify who built a public image, which
source it contains and whether the exact artifact passed validation.
This decision defines future release requirements. It leaves the current
CI workflow and [development image](../development/LOCAL_ENVIRONMENT.md) unchanged.

## Decision

### Build and publication authority

- **Local-first.** Agents run the full [local quality and security gates](../development/HARNESS.md)
  before human review and again on the final commit before pushing.
  Never publish the development image or use developer binaries as release inputs.
- **CI-minimal.** Integration CI independently checks essential properties
  under [ADR-011](011-testing.md). Its jobs have no publication authority.
- **Human-in-the-loop.** Require explicit maintainer authorization for publication
  and a protected, versioned Git tag pointing to the approved commit. Verify
  the tag, version and full commit ID before building and again before publication.
  Neither a passing check nor a tag alone authorizes publication.
- **Release-authoritative.** Only the official release pipeline builds and
  publishes official artifacts. Build from a clean checkout of that exact
  commit. Promote only the digests that passed the release gates, without rebuilding.

### Runtime image

Use a multi-stage build to produce an OCI image index for Linux AMD64 and
ARM64. Keep the compiler, shells and development tools out of the minimal
final images. Evaluate scratch and distroless bases during implementation
against linking, runtime library and certificate requirements. Run as a
non-root user and preserve [ADR-010](010-security.md) listener defaults.
Test startup, operation and shutdown on both platforms with Docker, Podman
and Kubernetes before release.

### Required release gates

1. Pin the Rust toolchain and build tools, use Cargo.lock with locked builds,
   pin base images by digest and verify downloaded inputs. Apply
   [ADR-000](000-open-source.md) to all direct and transitive build and runtime
   components, including base layers. Require open-source, GPL-compatible
   components and prefer open-source release tooling.
2. Run release quality checks and validate each final platform image.
   Generate an SPDX or CycloneDX SBOM per image and scan the final artifacts
   for vulnerabilities against a documented blocking policy. The local
   [development image scan](../development/SECURITY.md#development-image-gate)
   covers a different artifact.
3. Record build provenance linking the tag, commit, builder, build inputs and
   pipeline run to platform and index digests. Sign the images and index by
   digest with Sigstore/Cosign. Verify signatures against the expected release
   identity and match provenance and SBOMs to their subjects before promotion.
4. Apply least privilege. Keep signing and registry write access out of
   builds and PR jobs. Scope each permission to the release step that needs it.
   Block publication if any required gate fails, is skipped or lacks evidence.

Distribute the corresponding source, including necessary build scripts,
the [GPL-3.0-only license](../../LICENSE) and applicable component licenses
and notices with each release. Link these materials, signatures, SBOMs,
provenance and verification instructions to the published digests.

### Distribution and versioning

Use Semantic Versioning. Publish public images to GitHub Container Registry
(GHCR) under `ghcr.io/mtzorzi/beecache`. Future examples include
`ghcr.io/mtzorzi/beecache:0.1.0` for version discovery and
`ghcr.io/mtzorzi/beecache@sha256:<digest>` for immutable selection.
Pin the index digest for multi-platform deployments. Decide whether and
when to publish `latest` during implementation.

## Alternatives considered

| Registry | Benefit | Trade-off |
| --- | --- | --- |
| GHCR (selected) | Repository integration simplifies publication and keeps initial operating costs low. | Publication depends on GitHub availability and package permissions. |
| Docker Hub | Familiar discovery and pull workflow for Docker users. | Separate account and permissions to manage, with potential pull limits. |
| Harbor | Self-hosted access controls and replication support private mirrors. | The operator must maintain the service, storage, upgrades and backups. |
| Self-hosted OCI Distribution | A small registry service gives direct control over storage and hosting. | The operator must integrate access control, monitoring and recovery. |

## Consequences

Prefer free services. Keep the destination and credentials separate from the
build recipe so Docker Hub, Harbor or another OCI registry can serve the same
images. Verify digests and transfer verification evidence when mirroring.
Neither local builds nor runtime may require GitHub or a proprietary service.

Testing both platforms and maintaining release evidence adds work to each
release. Pinned inputs and provenance support investigation and comparison
of independent builds. Reproducible builds remain a goal to verify.
