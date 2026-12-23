# BeeCache development environment

Use a trusted full clone, Git, Bash, standard Unix utilities and a local Linux
container engine of the same architecture as the host (amd64 or arm64).
No IDE, desktop suite, cloud service or emulator is required.

## Prepare the host

- **Linux** — install Podman from your distribution. On Ubuntu with
  systemd use `sudo apt install git podman uidmap passt`. Confirm your
  account has subordinate UID/GID ranges in /etc/subuid and /etc/subgid.
  Run `podman info` as your normal user. Prefer rootless mode. On SELinux
  systems use an appropriately labelled project directory and volume.
  Do not disable enforcement or relabel your home.
- **Windows** — install Ubuntu with `wsl --install -d Ubuntu` from an
  administrator PowerShell if needed. Confirm version 2 with `wsl -l -v`.
  Follow the Linux steps inside Ubuntu. Clone in ~/code on the Linux
  filesystem, outside /mnt/c. Use WSL Bash and edit through the WSL share.
- **macOS** — install Git and Podman (e.g. `brew install git podman`).
  Run `podman machine init` once and `podman machine start` when stopped.
  Use a native Intel VM on Intel or arm64 VM on Apple Silicon. Run
  `podman info`. Share both checkout and common Git paths with the VM.
  For Docker Engine a native Linux VM such as Colima with the Docker CLI
  is another option (`brew install colima docker`, then `colima start`).

For Docker Engine on Linux or WSL, install the distribution's engine and
CLI, start the daemon and verify `docker info` without sudo. Prefer rootless.
Avoid remote daemons. Bind paths must exist on the engine host.

## Daily workflow

From the checkout, fetch the base on the host using your own Git setup.

```bash
git fetch origin main
# Host prerequisites: Python 3.10+, curl, tar, sha256sum or shasum
./scripts/install-grype.sh
./scripts/dev.sh build
./scripts/dev.sh test
./scripts/dev.sh check
./scripts/dev.sh shell
# Inside Bash
id
cargo build --locked
exit
./scripts/dev.sh run
# Ctrl-C to stop
```

Both `build` and `scan` build an untagged candidate and run the same host
image gate. Run either once per validation. The working tag changes only
after a successful scan. A failed scan leaves any prior tag untouched.
On first setup there is no runnable image until a build passes. After a
failure stop and resolve it before testing changes. An older tag may still
be runnable and does not prove the current recipe passed. Rebuild once
when upgrading from an earlier launcher that tagged before validation.

Podman takes precedence when installed. Use `./scripts/dev.sh --runtime docker build`
and the same flag for each command, or export
`BEECACHE_CONTAINER_RUNTIME=docker` (also accepts podman). An unavailable
selected engine fails. Build again after changing engines, identity, image
instructions or architecture. Run commands never pull a missing dev image.

Edit on the host with any editor or agent. Run commands from its terminal.
The shell sees live files under /workspace read-only. Run formatting in
check mode there and apply edits on the host. Keep Git writes, agent logins
and PR operations outside. Use standard Git worktrees with an absolute
gitdir pointer to the main clone's .git directory. Paths containing colons
are unsupported. Both source and common Git metadata must be readable.
Docker rootless maps host ownership to container root, so private modes may
prevent non-root reads. Prefer Podman keep-id for such checkouts. Do not
grant broad permissions to private files.

The check command invokes [check-local.sh](../../scripts/check-local.sh)
unchanged. Follow [HARNESS](HARNESS.md) before review and on the final commit.
For native Linux or WSL install Rust 1.100.1 with rustfmt and Clippy, Git,
a C build toolchain, Bash, Python 3 and the [security tools](SECURITY.md).
Run `./scripts/check-local.sh` directly.

## Isolation and troubleshooting

Only the Containerfile enters the build context. The official Debian-based
Rust image is pinned by multi-architecture digest. Rustup verifies matching
components. The [Containerfile](../../Containerfile) checks SHA-256 before
extracting [cargo-deny](https://github.com/EmbarkStudios/cargo-deny/releases/tag/0.22.3)
and the [Gitleaks](https://github.com/gitleaks/gitleaks/releases/tag/v8.30.1) source.
An isolated build stage verifies Go 1.27.5 and builds Gitleaks with updated
modules. Go and its module cache stay in the builder. Rebuild after 008.02
before running checks. For container changes use the host-side
[image gate](SECURITY.md#development-image-gate) and record the scan result.
For updates verify both architectures against official release assets and
align the security gate pins. These are local development tools. The project
remains GPL-3.0-only. Never publish this image.

The non-root process has no added capabilities, host home, engine socket,
credential forwarding or published ports. Network access is needed for
downloads and current security data. Keep secrets out of the checkout,
including ignored files and Git URLs. Read-only mounts still allow reading.
Only run trusted code. Use the smoke gate for a loopback client and server
in one container. Separate runs have separate network namespaces.

Named volumes cache Cargo downloads and target artifacts across commands.
List them with `podman volume ls` or `docker volume ls`. Names include
architecture, UID, GID and a checksum of the physical checkout path.
Moving a checkout starts a new cache. To diagnose reuse compare
`stat /cache/target/release/beecache` in two shells across checks.
If a cache becomes unusable, stop users of that worktree and remove only
its verified volume with the engine's volume rm command. This discards
cached builds and downloads. Never store credentials in the cache.
