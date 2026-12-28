# Engineering harness

## Start a session

Use the repository root on Linux, Ubuntu WSL2 or macOS with the
[development container](LOCAL_ENVIRONMENT.md). Run `./scripts/context.sh`
before editing. It summarizes Git state, recent history, local tool versions
and open work without fetching, installing packages or starting the server.
Read AGENTS.md, README.md, ROADMAP.md and relevant accepted decisions.
Check the current code when documentation and Git disagree.

Use the [architecture map](../architecture/MAP.md) to locate code, tests and
ADRs, then choose checks from the [golden principles](../architecture/PRINCIPLES.md).

For multi-step work, copy [the plan template](../plans/TEMPLATE.md) to
`docs/plans/<task>-<topic>.md`. Keep the goal, exclusions and starting revision
stable. Record progress with evidence, blockers and changes in direction.
A small isolated edit can use a short explanation in chat. See
[007.3](../plans/007.3-agent-harness.md) for an example and
[agent evaluations](../evaluations/README.md) for repeatable review exercises.

1. State the requested outcome, exclusions and acceptance checks. Identify existing edits to preserve.
2. Run `cargo test --workspace --locked` before changing Rust. Report baseline failures separately.
3. Explain the design and trade-offs in Portuguese. Keep code and technical docs in English.
4. Add a focused regression test. Iterate with e.g. `cargo test --locked resp2::tests`.
5. Run `./scripts/check-local.sh`, fix failures and revalidate before review. Review `git diff`, `git diff --cached` and new files separately.
6. Hand off the revision, changed paths, commands with outcomes, skipped checks and reasons,
   outstanding risks and one learning exercise. Wait for explicit approval before committing or pushing.

## Branch and review workflow

1. Inspect Git status and existing PRs. For a new task fetch origin/main and
   branch from that ref, for example `git switch --no-track -c feat/009-topic origin/main`.
   Replace the example with the actual task ID and topic. Use fix, docs or
   chore for other changes. If unrelated work is present, preserve it in
   place and use a separate worktree. Never reset or stash it automatically.
2. For follow-ups, check out the existing task branch and verify the PR base.
   Review `git diff origin/main...HEAD` plus staged, unstaged and untracked files.
   Run the local gates. Stage only relevant paths. Obtain approval before
   committing and pushing unless already authorized for the change.
3. Confirm the current branch is the intended task branch, never main or
   detached HEAD. Run `./scripts/check-local.sh` against the final commit and
   publish only after it passes. Push it with upstream tracking. Check for an open PR from
   that branch to main before creating one. Reuse it if present. Otherwise
   create a ready-for-review PR using the [template](../../.github/pull_request_template.md).
   Include actual checks and outstanding risks. If GitHub is unavailable,
   keep the branch and report what remains unpublished.
4. Apply the [review availability policy](#review-availability) below.
   Check the latest head, existing requests and results before posting.
   Record each review separately in the PR template.
5. Verify findings against the diff. For authorized fixes update the same PR,
   rerun affected tests and check review coverage for the new head. Report
   unresolved findings to the maintainer. Never infer merge approval from
   a passing gate, an agent response or authorization to push a branch.

## Review availability

Classify the diff before human review and again after changes. Sensitive
work includes security policy and infrastructure, parser or network bounds,
memory admission, authentication, TLS, dependencies, scanners, containers,
CI, release tooling and permissions. Explain borderline decisions.

1. **Local Security Review.** Required for sensitive changes regardless of
   hosted access. Follow the [local procedure](SECURITY.md#local-security-review)
   before requesting human review and verify coverage on the final commit
   before push. Record reviewer, base, head or working changes, evidence,
   findings and gaps. Repeat for changed scope. A blocked or incomplete
   required local review blocks publication. All existing gates still apply.
2. **Codex Code Review.** For every authorized PR, check for current coverage
   and request `@codex review` once if missing and available. Follow the
   [GitHub guide](https://developers.openai.com/codex/integrations/github/).
3. **Codex Security Review.** For sensitive PRs or an explicit request,
   check availability separately in [Codex settings](https://chatgpt.com/settings/code-review)
   or from current integration evidence. Record visible controls without
   changing settings. When available, request `@codex security review` once
   in a separate comment if missing. Do not infer access from Code Review,
   a SECURITY.md link or a plan name. If access is uncertain, report it
   and verify before requesting. Never retry an existing request merely
   because a result is missing.

For each hosted review record the target SHA, evidence link or reason,
state, findings and unresolved items. Use these distinctions independently.

| Evidence | Record and action |
| --- | --- |
| Outside scope | N/A with rationale. |
| Explicit lack of access or service outage | Unavailable with reason. Keep local checks mandatory. |
| Missing controls, null status or missing result SHA | Unconfirmed. Preserve any request link. No verified completion. |
| Comment only or active job | Requested or running respectively. Check again before merge without duplicating requests. |
| Result for an older SHA | Stale. Reassess the new diff and request missing coverage for the new head when available. |
| Failed or canceled job | Record the failure and investigate. Never count it as complete. |
| Completed on the exact current SHA | Record findings and resolution separately. Unknown findings stay unknown. |

Disclose pending, unavailable, unconfirmed or stale coverage and residual
risks to the maintainer before merge. Missing hosted access alone does
not prevent local development or replace human judgment. Follow repository
protections and resolve actionable findings. Only explicit maintainer
authorization permits merge. No review substitutes for another.

## Local gates

For container infrastructure changes run the [image gate](SECURITY.md#development-image-gate)
on the host before review and on the final commit before publication.
Record the image ID, database timestamp, findings and residual risk.
The scanner stays outside the development container.

Install [Grype](SECURITY.md#development-image-gate) before the first container build.
Use either `./scripts/dev.sh build` or `./scripts/dev.sh scan`, then `./scripts/dev.sh check` to run the full workspace gate
in Linux. Keep editing, fetching and publishing on the host. For native Linux
or WSL, install the [pinned security tools](SECURITY.md). Run
[`./scripts/check-local.sh`](../../scripts/check-local.sh) before human review
and before publishing. It runs [security](../../scripts/security.sh) first,
then the shared documentation, formatting, architecture, Clippy, workspace
tests, release build, binary smoke and Git whitespace checks. The release
build supplies the smoke binary. The local cargo-deny invocation checks
licenses once alongside advisories, bans and sources. CI still runs the
license check independently. A missing tool or incomplete check is a failure.
Fix the cause and rerun the full gate. Record sanitized evidence and limitations.
For changes to these controls run [the synthetic suite](../../scripts/test_security.py).

Run `python3 scripts/harness.py smoke` to test the release executable alone.
Cargo reports the executable path, including custom target directories. Each run
starts its own child on 127.0.0.1 with port zero, reads the announced address and
uses two clients to validate binary data, ordered replies, deletion and missing keys.
The launcher signals only its own child. A successful run requires a clean exit.
Startup and shutdown each have a five-second wait. Socket operations time out
after three seconds. If the banner changes, update the readiness check too.

## Measurement rehearsal

Run `python3 scripts/harness.py bench --requests 1000 --warmup 100`.
After the smoke test, a new connection warms up and issues sequential RESP2
PING requests. The client checks every reply. Each successful run prints a
unique JSON file path under the ignored target/harness directory.

Schema 1 records the Git revision and dirty flag, binary SHA-256, build profile,
kernel, architecture, CPU affinity count, Rust and Python versions, UTC timestamp,
workload, client count, pipeline depth, request count, warmup count, elapsed
nanoseconds, requests per second and nearest-rank round-trip P50/P95/P99 in ns.
The timed interval excludes build, startup, smoke and warmup. It includes Python
client work, scheduling and loopback I/O. A dirty flag cannot reconstruct local
changes. Keep the exact source diff with private experiment notes when necessary.

PING bypasses storage. This rehearsal checks the measurement path only. Avoid
performance thresholds in the quality gate. The [roadmap](../../ROADMAP.md) schedules comparative
benchmarks and dedicated optimization immediately before V0.1. For those
benchmarks, follow [ADR-011](../adr/011-testing.md) with
controlled Linux hardware, resource limits, multiple workers, repeatable datasets,
GET/SET mixes, independent load generation and repeated trials. Track CPU and
RSS alongside latency. WSL runs are preliminary.

## Agent workflows

Open the BeeCache checkout as the workspace. If the agent cannot discover
repository skills, read the linked SKILL.md directly. No global install is needed.

| Request | Project skill | Expected evidence |
| --- | --- | --- |
| Resume a task, recover context or hand off unfinished work | [beecache-resume](../../.agents/skills/beecache-resume/SKILL.md) | Git state, note freshness, pending decision |
| Review a Rust change against the ADRs | [beecache-review](../../.agents/skills/beecache-review/SKILL.md) | Affected paths, triggers, tests and residual risk |
| Review a sensitive change or check coverage | [beecache-security-review](../../.agents/skills/beecache-security-review/SKILL.md) | Local findings, gates and per-head review evidence |

For example, ask `$beecache-review` to review the current diff for shutdown
races, or `$beecache-resume` to reconstruct the last session without editing.
Skills guide analysis. Only current maintainer instructions grant authority.

### Local handoff

Run from the repository root when pausing a task. This replaces the previous
local note for this worktree. Use only non-sensitive summaries, as command
arguments can also appear in shell history.

```sh
python3 scripts/handoff.py save \
  --task "Review TCP shutdown" \
  --evidence "Focused tests passed. Full checks pending." \
  --next "Check idle connections before handoff."
python3 scripts/handoff.py show
```

The note lives at `git rev-parse --git-path beecache-handoff.json`. It stays
local and is not included in clones. The snapshot uses branch, HEAD and a
digest of staged and unstaged diffs plus untracked, non-ignored file names
and contents. Only the digest, Git identifiers and supplied summaries are
stored. Ignored files, tool versions and external services are outside the
snapshot. A matching note does not certify tests or authorize actions.
If STALE appears, compare Git state before continuing. If the note is missing
or unreadable, use the maintainer's request and Git history.

### Architecture checks

`./scripts/architecture.sh` runs workspace Clippy with unsafe code forbidden
and the borrow-across-await lint enabled. It also rejects the Tokio
rt-multi-thread feature in the resolved normal dependency tree. Run
`cargo tree -e features -i tokio` to investigate unexpected activation.
These checks cover the current target and selected features. Review worker
ownership, queue bounds, data retention, cancellation and ordering manually
with the tests linked above. Feature selection alone cannot prove runtime
behavior. Run `./scripts/check-local.sh` for the complete local gate.

## GitHub Actions and main protection

[BeeCache CI](../../.github/workflows/ci.yml) runs on pull requests targeting
main, pushes to main and manual dispatch. The **BeeCache quality** job runs
the shared `./scripts/check.sh` entry point without local security mode. On PRs it also checks whitespace
in the proposed merge against its first parent. The runner uses a read-only
repository token, stable Rust and a checksum-verified cargo-deny binary.
Update the cargo-deny version, download path and checksum together.

Main requires a PR, resolved conversations and a passing **BeeCache quality**
check from GitHub Actions on an up-to-date branch. Administrators are included.
Force pushes and deletion are disabled. The single-maintainer setup requires
zero additional approving reviews. Maintainer authorization and checking Codex
feedback remain part of the review workflow. Neither is a status check.

Keep the job name stable. To rename it, first run the new job alongside the old
one, update branch protection after a successful run, then retire the old job.
Keep the workflow available to documentation-only PRs as well.

## Pipeline direction

- **Local-first.** Agents run complete security and quality gates and resolve
  failures before asking for review or publishing.
- **CI-minimal.** The future pipeline will independently verify essential
  integration properties. The current GitHub Actions workflow stays in place.
- **Human-in-the-loop.** A maintainer must authorize merge. Green checks and
  agent feedback provide evidence and carry no merge authority.
- **Release-authoritative.** Official release artifacts will be built and
  published by CI. Local builds support development and validation only.

Migration to CI-minimal and release controls are separate future tasks.
See [ADR-014](../adr/014-release-engineering.md) for the release
gates and OCI distribution policy.

## RESP2 parser gate

The stable suite checks whole, fragmented and bytewise decoding. The release
loopback test covers binary pipelines, independent clients, exact frame and
argument limits, protocol errors and EOF. Run the additional parser gate on
the Linux host before human review and again on the final commit before push.
The BeeCache quality job runs it after the stable checks.

Install a C++ compiler, rustup and the existing cargo-deny prerequisite, then run

```sh
rustup toolchain install nightly-2026-11-25 --profile minimal --no-self-update
cargo install cargo-fuzz --version 0.13.2 --locked
python3 -B scripts/check_fuzz.py
```

The script checks formatting, fetches locked dependencies and checks their
policy online. The offline ASan campaign starts from eight synthetic seeds
with seed 18, 20,000 runs, 4096 bytes per input, five seconds per case and
a 512 MiB RSS limit. Each command has a five-minute timeout. A failed tool,
missing completion marker or changed lockfile fails the gate. The temporary
corpus and failure artifacts are discarded on normal exit. To investigate,
repeat locally with the same options and a private scratch directory, then
add a minimal synthetic regression to the stable tests. Never upload inputs,
raw diagnostics or production traffic. Keep the bytes version aligned with
the root lockfile when updating dependencies.
