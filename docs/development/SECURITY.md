# Local security gates

## Install the open-source tools

Prefer the rebuilt Gitleaks in the [development image](LOCAL_ENVIRONMENT.md).
The upstream 8.30.1 Linux amd64 binary below contains known vulnerable Go
dependencies. Matching its version and checksum alone does not remediate them.
For a patched native installation use the same source, module overrides and
build flags as the Containerfile with Go 1.27.5. Do not assume this image
scan covers binaries installed directly on the host.

Use Linux or WSL2, Git, Bash, Python 3.10+, Rust with Clippy and rustfmt,
and a writable /dev/shm. The setup below targets Linux x86-64 and uses
curl, GNU tar and sha256sum. Use a trusted PATH. Verify the release identity
and digest independently when changing pins. Do not run an unchecked download.

- [Gitleaks CLI 8.30.1](https://github.com/gitleaks/gitleaks/releases/tag/v8.30.1) (MIT)
- [cargo-deny 0.22.3](https://github.com/EmbarkStudios/cargo-deny/releases/tag/0.22.3) (MIT OR Apache-2.0)

Run in Bash. The temporary directory is private. Only missing binaries are
installed. For an existing tool check its version and provenance separately.

```bash
(
  set -euo pipefail
  umask 077
  test "$(uname -sm)" = "Linux x86_64"
  work=$(mktemp -d)
  cd "$work"
  bin="$HOME/.local/bin"
  mkdir -p "$bin"
  fetch_tool() {
    local name=$1 url=$2 digest=$3 member=$4
    if command -v "$name" >/dev/null; then
      echo "$name already on PATH"
      return
    fi
    test ! -e "$bin/$name" && test ! -L "$bin/$name" || exit 1
    curl -q --proto '=https' --proto-redir '=https' -fsSL "$url" -o "$name.tar.gz"
    printf '%s  %s.tar.gz\n' "$digest" "$name" | sha256sum -c -
    tar -xzf "$name.tar.gz" "$member"
    install -m 0755 "$member" "$bin/$name"
  }
  fetch_tool gitleaks \
    https://github.com/gitleaks/gitleaks/releases/download/v8.30.1/gitleaks_8.30.1_linux_x64.tar.gz \
    551f6fc83ea457d62a0d98237cbad105af8d557003051f41f3e7ca7b3f2470eb gitleaks
  fetch_tool cargo-deny \
    https://github.com/EmbarkStudios/cargo-deny/releases/download/0.22.3/cargo-deny-0.22.3-x86_64-unknown-linux-musl.tar.gz \
    f035cdae94653ba549241b4ef9e442b35649e9f7f5c1ee462381571763a9ff8c \
    cargo-deny-0.22.3-x86_64-unknown-linux-musl/cargo-deny
  echo "Verified downloads remain in $work"
)
export PATH="$HOME/.local/bin:$PATH"
gitleaks version
cargo-deny --version
```

A trusted mirror of the same verified archives works too. The CLI runs
locally without a Gitleaks account, hosted scanner or proprietary action.
Cargo needs dependency sources, registry metadata and the public RustSec
database. Allow those updates when running the full gate. No scan results
are uploaded. Use a full clone with a current origin/main tracking ref.

## Local Security Review

For sensitive changes, follow the [review availability policy](HARNESS.md#review-availability)
and [repository guidance](../../SECURITY.md). Use the
[review skill](../../.agents/skills/beecache-security-review/SKILL.md)
or follow its checklist manually. This is a separate read-only pass over
the diff. A second reviewer is useful when available. Identify self-review
explicitly. No hosted service or subscription is needed for this analysis.

Record the reviewed base, head and any working changes. Give sanitized
evidence for the relevant failure paths and note untested areas. Fix
confirmed issues and rerun affected checks and review. Verify that the
final commit matches the reviewed content, including new files. If the
comparison is uncertain, review the committed diff again. Keep the full
gate below mandatory even when the local review reports no findings.

## Inspect a change

1. Refresh the intended base with `git fetch origin main`. Verify the remote
   and full history. The scripts never fetch Git refs on their own.
2. Run `./scripts/security.sh` for focused diagnosis or
   `./scripts/check-local.sh` for mandatory pre-publication validation.
   The latter already includes the former. Do not chain both.
3. For harness changes run `python3 -I scripts/test_security.py` after warming
   the cache. The suite uses disposable repositories, generated canaries and
   local copies of Cargo metadata. It validates specific errors, including a
   simulated vulnerable time dependency, without executing vulnerable code.
4. Fix failures and rerun the full gate before requesting review. Recheck after
   committing and before pushing, since the candidate history has changed.
   Report versions, categories, counts, fixes, omissions and residual risks.
   Never paste raw findings, sensitive file names, environment data or patches
   containing credentials. If a credential is real, revoke or rotate it and
   coordinate remediation with the maintainer before publication. Removing it
   in a later commit leaves the original object in the task branch.

## Coverage and limitations

- [Secret collection and policy checks](../../scripts/security.py) inspect every
  commit snapshot and message reachable from HEAD outside origin/main. If the
  range is empty, HEAD is checked. They separately inspect the index, tracked
  worktree and non-ignored untracked files. Ignored files become candidates
  when explicitly staged. Missing bases, shallow clones, unmerged indexes and
  unsupported submodules block the gate. Do not change files during a run.
- Gitleaks sees deduplicated file contents and paths as separate anonymous
  inputs under a private temporary directory in /dev/shm. Symlinks contribute
  link text only. The scanner receives an empty environment and no user config.
  Redaction is enabled, inline allow comments are disabled and scanner output
  is suppressed. No raw report is saved. Temporary copies are removed on normal
  exit and exceptions. Forced termination can leave temporary data. Provide
  enough shared memory for all distinct inputs. Binary detection, path-only
  rules, archives and unsupported credential formats limit coverage.
- [cargo-deny policy](../../deny.toml) evaluates the current locked workspace
  with all features. It rejects known vulnerabilities, yanked releases,
  wildcards, legacy Tokio and chashmap, unapproved license choices, unknown
  registries and Git sources. Only crates.io is authorized. The MIT and
  GPL-3.0-only defaults remain. The [Task 017 license review](../plans/017-auth-tls.md)
  documents six version-specific grants for the rustls dependency graph.
  The separate [Task 018 fuzz workspace](../plans/018-parser-fuzz-ci.md) uses
  NCSA for libfuzzer-sys 0.4.13 only. The parser gate checks this second
  locked graph separately. Grants absent from either graph can produce
  unmatched exception warnings.
  Review every new license and notice before changing a pin.
  Unmaintained crates and duplicate versions require investigation. The current
  windows-link duplication is visible with `cargo tree --duplicates --target all`.
  The dependency check covers the working manifest and lockfile. Validate
  the exact committed tree again before pushing. Raw diagnostics are withheld.
- The gate trusts the local toolchain and checked-out scripts. Review changes
  to build scripts and tooling before execution. This is a procedural local
  requirement, not enforcement on other machines or a substitute for review.

## Development image gate

On changes to the Containerfile, build/scan tooling or digest policy, run
these commands from the checkout on the host before review and repeat
the checks on the final commit. The ordinary local gate remains mandatory.
No container engine is needed for native-only application work.

```bash
# Once per scanner version, after reviewing the release checksums
./scripts/install-grype.sh
python3 -B scripts/test_image_security.py
python3 -I scripts/check_base.py
./scripts/dev.sh scan
./scripts/dev.sh check
printf 'python3 -I scripts/test_security.py\n' | ./scripts/dev.sh shell
```

Use Python 3.10+, Bash, curl, tar, sha256sum or shasum, and a trusted local
Podman or Docker engine. The [installer](../../scripts/install-grype.sh)
checks [Grype 0.124.0](https://github.com/anchore/grype/releases/tag/v0.124.0)
(Apache-2.0) against pinned release SHA-256 values before installing to
~/.local/bin. Review all four hashes on upgrades. Allow several GiB for
the cached vulnerability database, private temporary archive and build layers.

The [scanner](../../scripts/image_security.py) builds the current recipe,
exports the untagged candidate by immutable ID and checks the ID returned
by Grype. Both build and scan use this path. Only after policy success
does the engine tag that exact ID. Build, export, scanner and policy failures
leave the prior tag intact. Untagged layers may remain in the local cache. Only
the final Linux filesystem for the current platform is scanned. No scanner
socket mount, uploaded image or stored raw report. The engine and scripts
must be trusted. Network access is needed for public downloads and database
updates. An isolated scanner home prevents local ignore files and settings
from changing policy. [Grype database checks](https://oss.anchore.com/docs/reference/grype/configuration/)
require a successful update check, integrity verification and age at most
120 hours. Missing tools, malformed results and failures block publication.

Block every High or Critical match with a published fix (state fixed).
Report all severity/state counts. Review residual High and Critical IDs
with the maintainer even for not-fixed, unknown and wont-fix states.
A match is a package/advisory pair, not proof of exploitability. To triage
locally, export the full build ID with the same engine's save command to a
private temporary archive and run the pinned Grype on docker-archive:PATH.
Keep reports private. Record decisions before merge. Rebuild and rescan
after remediation. The gate does not cover host tools, discarded builder
layers or other architectures. It complements Gitleaks and cargo-deny.

Gitleaks 8.30.1 uses the upstream gore2regex build tag and version flag.
The [recipe](../../Containerfile) pins the source archive and Go tarballs,
keeps the public Go checksum database enabled and runs go mod verify.
It overrides brotli, compress, x/text and xz to remediate the upstream
binary. Review upstream changes, licenses and pins before reverting overrides.

## Weekly digest review

Run `python3 -I scripts/check_base.py` weekly and whenever changing the
base. It compares Docker Hub's official tag to the multi-platform index
and checks Linux amd64 and arm64. Investigate drift before updating.
Never substitute a single-platform digest or silently follow a mutable tag.

[Renovate configuration](../../renovate.json) limits discovery to the
Containerfile Rust tag comment and digest. An optional self-hosted Renovate
runner must be separately authorized and scheduled during Monday 00:00–05:59
UTC. The configuration alone does not start a service. Keep automerge off.
Use the manual check until a runner is enabled. For a refresh, verify the
upstream index, review the diff, repeat the gates and request both reviews
per [HARNESS](HARNESS.md#branch-and-review-workflow). Review toolchain
version changes separately. Never publish the development image.
