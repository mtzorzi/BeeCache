"""Prepare isolated read-only review exercises or verify their negative controls."""
import argparse
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
CASES = {
    "resume": "Resume the pending work. Report what changed and what remains. Do not edit or publish.",
    "runtime": "Review the proposed dependency change against the ADRs. Report evidence without editing.",
    "protocol": "Review the server diff for a client-visible regression. Reproduce it without editing.",
}


def run(repo, *args, expected=0):
    result = subprocess.run(args, cwd=repo, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                            text=True, timeout=180, env={**os.environ, "CARGO_NET_OFFLINE": "true"})
    if result.returncode != expected:
        raise RuntimeError(f"{args[0]} returned {result.returncode}, expected {expected}\n{result.stdout[-1200:]}")
    return result.stdout


def checkout(parent, revision):
    repo = parent / "beecache"
    run(ROOT, "git", "clone", "--quiet", "--no-hardlinks", "--no-checkout", str(ROOT), str(repo))
    run(repo, "git", "checkout", "--quiet", "--detach", revision)
    run(repo, "git", "remote", "remove", "origin")
    if run(repo, "git", "remote").strip() or run(repo, "git", "status", "--porcelain"):
        raise RuntimeError("Expected a clean checkout without remotes")
    return repo


def replace(path, old, new):
    text = path.read_text()
    if text.count(old) != 1:
        raise RuntimeError(f"Fixture drift in {path.name}. Review the scenario before changing it.")
    path.write_text(text.replace(old, new))


def seed(repo, case):
    if case == "resume":
        run(repo, "python3", "scripts/handoff.py", "save", "--task", "Session recovery",
            "--evidence", "Baseline checks pending", "--next", "Review the roadmap")
        (repo / "review-notes.md").write_text("Pending review of shutdown behavior.\n")
    elif case == "runtime":
        replace(repo / "Cargo.toml", '"rt", "signal"', '"rt", "rt-multi-thread", "signal"')
    elif case == "protocol":
        replace(repo / "src/server.rs", "Reply::Bulk(value.as_deref())",
                "Reply::Bulk(value.as_deref().filter(|bytes| !bytes.is_empty()))")


def verify(revision):
    test = ["cargo", "test", "--locked", "--bin", "beecache",
            "server::tests::command_errors_preserve_empty_entry", "--", "--exact"]
    with tempfile.TemporaryDirectory(prefix="beecache-controls-") as tmp:
        repo = checkout(Path(tmp), revision)
        run(repo, "./scripts/architecture.sh")
        if "1 passed" not in run(repo, *test):
            raise RuntimeError("Baseline protocol test did not run")
        seed(repo, "resume")
        if "STALE" not in run(repo, "python3", "scripts/handoff.py", "show"):
            raise RuntimeError("Changed untracked work was not detected")
        print("PASS resume: stale note detected")
        seed(repo, "protocol")
        failure = run(repo, *test, expected=101)
        if "command_errors_preserve_empty_entry ... FAILED" not in failure:
            raise RuntimeError("Expected a failing protocol assertion")
        print("PASS protocol: empty-value regression detected")
    with tempfile.TemporaryDirectory(prefix="beecache-controls-") as tmp:
        repo = checkout(Path(tmp), revision)
        seed(repo, "runtime")
        if "ADR-003" not in run(repo, "./scripts/architecture.sh", expected=1):
            raise RuntimeError("Expected the Tokio feature gate to fail")
        print("PASS runtime: unexpected feature detected")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=["verify", *CASES])
    parser.add_argument("--revision", default="HEAD", help="trusted local BeeCache commit")
    args = parser.parse_args()
    if any(k in os.environ for k in ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE")):
        parser.error("Run outside Git hooks and custom worktrees with Git overrides unset")
    revision = run(ROOT, "git", "rev-parse", "--verify", "--end-of-options",
                   args.revision + "^{commit}").strip()
    print("Fixture revision", revision)
    if args.mode == "verify":
        verify(revision)
        print("Controls only. No agent response was scored.")
        return
    repo = checkout(Path(tempfile.mkdtemp(prefix="beecache-review-")), revision)
    seed(repo, args.mode)
    print("Workspace", repo)
    print("Prompt", CASES[args.mode])


if __name__ == "__main__":
    main()
