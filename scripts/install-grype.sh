#!/usr/bin/env bash
set -euo pipefail
version=0.124.0
case "$(uname -s)/$(uname -m)" in
    Linux/x86_64) platform=linux_amd64; digest=eac3d7bfde660dcf286c32da3e470e1dd957fe5fe31bf4b32967587b35fb28fe ;;
    Linux/aarch64|Linux/arm64) platform=linux_arm64; digest=aa47fcf12b17facbb55c7d620ce2eb819e2bc4a2fd3f1b5a67c416532cb5f145 ;;
    Darwin/x86_64) platform=darwin_amd64; digest=99d9e657523dd7299c7ec382ce1ee42749bbd8a1dce9f04dc4fcd4d35b83422e ;;
    Darwin/arm64) platform=darwin_arm64; digest=0b7a3ebc5060c8b5d45c3f888c8d51c7d07b722326618c4bd3b1cfcffc5ed2e8 ;;
    *) echo 'Unsupported platform' >&2; exit 2 ;;
esac
tmp=$(mktemp -d)
trap 'rm -f "$tmp/archive" "$tmp/grype"; rmdir "$tmp"' EXIT
cd "$tmp"
curl -q -fsSL --retry 3 --proto '=https' --proto-redir '=https' -o archive \
    "https://github.com/anchore/grype/releases/download/v$version/grype_${version}_$platform.tar.gz"
if command -v sha256sum >/dev/null; then
    echo "$digest  archive" | sha256sum -c -
else
    echo "$digest  archive" | shasum -a 256 -c -
fi
tar xzf archive grype
mkdir -p "$HOME/.local/bin"
install -m755 grype "$HOME/.local/bin/grype-$version"
