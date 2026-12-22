# Initial task — M0: review foundation and verify environment

Copy the foundation into the BeeCache repository, review it, and start a Codex task with the brief below. Do not overwrite existing repository files without inspecting them first.

## Brief for Codex

You are working on BeeCache, an original GPL-3.0-only Rust cache and educational systems programming project. Read AGENTS.md, README.md, ROADMAP.md and docs/adr/README.md, then the ADRs. Work inside the WSL2 repository; do not change the Windows host or unrelated projects.

1. Inspect git status, repository remote and project layout. Confirm the expected repository name and report any conflicting or existing files.
2. Verify the environment with uname, rustc --version, cargo --version, rustfmt --version, cargo clippy --version, git --version and gh auth status (do not expose credentials). If a required tool is absent, propose the smallest installation steps rather than changing host settings or installing unrelated software.
3. Review the foundation for inconsistencies and flag them to the maintainer. Do not modify accepted architectural decisions without approval.
4. Propose a small first implementation task for M1 and explain which Rust concepts it will teach. Do not implement the server yet.
5. Report a short plan, the checks actually performed, and any remaining prerequisites. Ask for approval before committing, pushing, creating issues, or changing the remote.

Conversation language: Brazilian Portuguese. Repository code/docs: English. Do not include personal details in public documentation.

## Acceptance criteria

- Repository and WSL2 tooling verified.
- Foundation reviewed without claiming any code has been implemented.
- Maintainer understands the next small task and can review the initial documentation commit.
