#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

for tool in git python3 cargo cargo-deny gitleaks; do
    if ! command -v "$tool" >/dev/null; then
        echo "FAIL: missing required tool $tool" >&2
        exit 1
    fi
done
if ! version=$(gitleaks version 2>/dev/null) || [[ $version != 8.30.1 ]]; then
    echo 'FAIL: expected Gitleaks 8.30.1' >&2
    exit 1
fi
if ! version=$(cargo-deny --version 2>/dev/null) || [[ $version != 'cargo-deny 0.22.3' ]]; then
    echo 'FAIL: expected cargo-deny 0.22.3' >&2
    exit 1
fi
exec python3 -I scripts/security.py
