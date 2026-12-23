#!/usr/bin/env bash
set -euo pipefail
die() { echo "$*" >&2; exit 2; }
usage() { die "Usage: scripts/dev.sh [--runtime podman|docker] build|scan|shell|test|check|run"; }
runtime=${BEECACHE_CONTAINER_RUNTIME:-}
if [[ ${1:-} == --runtime ]]; then
    [[ $# == 3 && -n $2 ]] || usage
    runtime=$2
    shift 2
fi
[[ $# == 1 ]] || usage
case "$1" in
    build|scan) ;;
    shell) cmd=(bash) ;;
    test) cmd=(cargo test --locked --workspace) ;;
    check) cmd=(./scripts/check-local.sh) ;;
    run) cmd=(cargo run --locked) ;;
    *) usage ;;
esac
if [[ -z $runtime ]]; then
    if command -v podman >/dev/null; then runtime=podman; else runtime=docker; fi
fi
case "$runtime" in podman|docker) ;; *) usage ;; esac
command -v "$runtime" >/dev/null || die "Missing runtime: $runtime"
cd "$(dirname "$0")/.."
root=$(pwd -P)
uid=$(id -u)
gid=$(id -g)
[[ $uid != 0 && $gid != 0 ]] || die "Use a non-root account and group"
unset DOCKER_DEFAULT_PLATFORM
arch() {
    case "$1" in
        x86_64|amd64) echo amd64 ;;
        aarch64|arm64) echo arm64 ;;
        *) die "Unsupported architecture: $1" ;;
    esac
}
native=$(arch "$(uname -m)")
opts=(--rm --pull=never --cap-drop=ALL --security-opt=no-new-privileges)
build=(build -f Containerfile --build-arg "DEV_UID=$uid" --build-arg "DEV_GID=$gid")
if [[ $runtime == podman ]]; then
    machine=$(podman info --format '{{.Host.Arch}}')
    build+=(--http-proxy=false)
    opts+=(--http-proxy=false)
    if [[ $(podman info --format '{{.Host.Security.Rootless}}') == true ]]; then
        opts+=("--userns=keep-id:uid=$uid,gid=$gid")
    fi
else
    # Docker client proxy defaults can contain credentials.
    for name in HTTP_PROXY HTTPS_PROXY FTP_PROXY ALL_PROXY NO_PROXY \
                http_proxy https_proxy ftp_proxy all_proxy no_proxy; do
        build+=(--build-arg "$name=")
        opts+=(-e "$name=")
    done
    machine=$(docker info --format '{{.Architecture}}')
fi
[[ $(arch "$machine") == "$native" ]] || die "Use a native container engine"
image="localhost/beecache-dev:008.03-$native-$uid-$gid"
if [[ $1 == scan ]]; then
    exec python3 -I scripts/image_security.py "$runtime" "$image" "${build[@]}"
fi
if [[ $1 == build ]]; then
    context=$(mktemp -d)
    trap 'unlink "$context/Containerfile" && rmdir "$context"' EXIT
    cp Containerfile "$context/"
    (cd "$context" && "$runtime" "${build[@]}" -t "$image" .)
    exit 0
fi

common=$(git rev-parse --path-format=absolute --git-common-dir)
[[ $root != *:* && $common != *:* ]] || die "Bind paths cannot contain colons"
# Linked worktrees use an absolute gitdir pointer. Preserve that path.
if [[ -f .git ]]; then
    [[ $common == */.git ]] || die "Expected a standard linked worktree"
    opts+=(-v "$common:$common:ro")
fi
key=$(printf '%s' "$root" | cksum)
volume="beecache-$native-$uid-$gid-${key%% *}"
opts+=(-v "$root:/workspace:ro" -v "$volume:/cache"
       -e GIT_OPTIONAL_LOCKS=0 -e GIT_CONFIG_COUNT=1
       -e GIT_CONFIG_KEY_0=safe.directory -e GIT_CONFIG_VALUE_0=/workspace)
if [[ $1 == shell ]]; then
    opts+=(-i)
    if [[ -t 0 && -t 1 ]]; then opts+=(-t); fi
fi
exec "$runtime" run "${opts[@]}" "$image" "${cmd[@]}"
