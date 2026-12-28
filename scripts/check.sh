#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Run the scanner before tools that might quote source lines.
if [[ $# == 1 && $1 == --local ]]; then
    ./scripts/security.sh
elif [[ $# != 0 ]]; then
    echo 'Usage: scripts/check.sh [--local]' >&2
    exit 2
fi
python3 scripts/check_docs.py
cargo fmt --all -- --check
./scripts/architecture.sh
cargo test --locked --workspace
# The smoke harness builds the locked release workspace once and uses its binary.
if [[ $# == 0 ]]; then
    cargo deny check licenses
fi
python3 scripts/harness.py smoke
python3 -B scripts/check_transport.py
python3 -B scripts/check_parser.py
git diff --check
git diff --cached --check
