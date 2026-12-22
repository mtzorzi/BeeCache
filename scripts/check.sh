#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
python3 scripts/check_docs.py
cargo fmt --all -- --check
./scripts/architecture.sh
cargo test --locked --workspace
cargo build --locked --workspace --release
cargo deny check licenses
python3 scripts/harness.py smoke
git diff --check
git diff --cached --check
