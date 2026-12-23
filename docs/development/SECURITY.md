# Local security gates

## Install the open-source tools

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
  GPL-3.0-only allowlist is conservative. Review every new license and notice.
  Unmaintained crates and duplicate versions require investigation. The current
  windows-link duplication is visible with `cargo tree --duplicates --target all`.
  The dependency check covers the working manifest and lockfile. Validate
  the exact committed tree again before pushing. Raw diagnostics are withheld.
- The gate trusts the local toolchain and checked-out scripts. Review changes
  to build scripts and tooling before execution. This is a procedural local
  requirement, not enforcement on other machines or a substitute for review.
