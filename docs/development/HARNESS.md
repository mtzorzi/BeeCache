# Engineering harness

## Start a session

Use the repository root on Linux or Ubuntu WSL2. Run `./scripts/context.sh`
before editing. It summarizes Git state, recent history, local tool versions
and open work without fetching, installing packages or starting the server.
Read AGENTS.md, README.md, ROADMAP.md and relevant accepted decisions.
Check the current code when documentation and Git disagree.

| Area | Source and nearby tests | ADRs |
| --- | --- | --- |
| Binary entry ownership | src/storage.rs | 004 |
| Routing, admission and shutdown | src/engine.rs, src/engine/tests.rs | 003, 005, 008 |
| TCP and local access | src/engine/tcp.rs, src/engine/tests.rs | 003, 008, 010 |
| RESP2 framing | src/resp2.rs, src/resp2/tests.rs | 002, 010 |
| Commands and executable | src/server.rs, src/server/tests.rs, src/main.rs | 002, 008 |
| Tooling and measurements | scripts/, deny.toml | 000, 011 |

1. State the requested outcome, exclusions and acceptance checks. Identify existing edits to preserve.
2. Run `cargo test --workspace --locked` before changing Rust. Report baseline failures separately.
3. Explain the design and trade-offs in Portuguese. Keep code and technical docs in English.
4. Add a focused regression test. Iterate with e.g. `cargo test --locked resp2::tests`.
5. Run the checks below. Review `git diff`, `git diff --cached` and new files separately.
6. Hand off the revision, changed paths, commands with outcomes, skipped checks and reasons,
   outstanding risks and one learning exercise. Wait for explicit approval before committing or pushing.

## Local gates

Use Git, Bash, a Rust toolchain supporting the workspace and lockfile, rustfmt,
Clippy, cargo-deny and Python 3.10+ with the standard library. The first Cargo
build may fetch crates. The harness requires no Redis installation or cloud service.

Run `./scripts/check.sh`. The script stops on the first failed gate. It checks
formatting, Clippy, workspace tests, release build, licenses, the binary smoke
test and Git whitespace for tracked staged and unstaged changes. License policy
checks complement manual review of new dependencies and notices.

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
performance thresholds in the quality gate. For Task 008 follow ADR-011 with
controlled Linux hardware, resource limits, multiple workers, repeatable datasets,
GET/SET mixes, independent load generation and repeated trials. Track CPU and
RSS alongside latency. WSL runs are preliminary.
