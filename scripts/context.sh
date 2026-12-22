#!/usr/bin/env bash
# Read-only orientation for maintainers and agents. Keep payloads and secrets out.
set -euo pipefail
cd "$(dirname "$0")/.."
git status --short --branch --untracked-files=all
git log -3 --oneline
git diff --stat
git diff --cached --stat
for tool in rustc cargo python3; do
    "$tool" --version || printf 'Missing tool: %s\n' "$tool"
done
cargo deny --version || echo 'Missing cargo-deny'
printf '\nOpen milestones\n'
grep -E '^## |^- \[ \]' ROADMAP.md || true
printf '\nRead AGENTS.md, README.md, ROADMAP.md and docs/development/HARNESS.md.\n'
printf 'Select applicable decisions from docs/adr/README.md before editing.\n'
python3 scripts/handoff.py show
