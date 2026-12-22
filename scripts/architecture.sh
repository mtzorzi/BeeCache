#!/usr/bin/env bash
# Check compiled workspace code and the resolved production feature set.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo clippy --locked --workspace --all-targets -- \
    -D warnings -F unsafe_code -D clippy::await_holding_refcell_ref
tree=$(cargo tree --locked --workspace --edges normal --prefix none --format '{p}|{f}')
while IFS='|' read -r package features; do
    if [[ $package == tokio\ v* && ,$features, == *,rt-multi-thread,* ]]; then
        echo 'ADR-003: review Tokio rt-multi-thread activation before merging.' >&2
        exit 1
    fi
done <<< "$tree"
