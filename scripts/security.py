"""Local-only scanner. Never print repository content or raw tool output."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import tempfile

BASE = "refs/remotes/origin/main"


def git(*args):
    return subprocess.check_output(["git", "--no-replace-objects", *args],
                                   stderr=subprocess.DEVNULL)


def working_bytes(name):
    # Resolve every component relative to an open directory. Never open the
    # target of a symlink, even if a tracked directory was replaced by one.
    parent = os.open(".", os.O_DIRECTORY)
    try:
        *parents, leaf = name.split(b"/")
        for part in parents:
            child = os.open(part, os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=parent)
            os.close(parent)
            parent = child
        mode = os.stat(leaf, dir_fd=parent, follow_symlinks=False).st_mode
        if stat.S_ISLNK(mode):
            return os.readlink(leaf, dir_fd=parent)
        if not stat.S_ISREG(mode):
            raise SystemExit("FAIL: unsupported working tree entry")
        fd = os.open(leaf, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=parent)
        with os.fdopen(fd, "rb") as stream:
            if not stat.S_ISREG(os.fstat(fd).st_mode):
                raise SystemExit("FAIL: file type changed during scan")
            return stream.read()
    finally:
        os.close(parent)


def inputs():
    if git("rev-parse", "--is-shallow-repository").strip() != b"false":
        raise SystemExit("FAIL: complete Git history required")
    if git("rev-parse", "--show-toplevel").rstrip(b"\n") != os.getcwdb():
        raise SystemExit("FAIL: unexpected Git root")
    if subprocess.run(["git", "merge-base", BASE, "HEAD"], stdout=subprocess.DEVNULL,
                      stderr=subprocess.DEVNULL).returncode:
        raise SystemExit("FAIL: fetch origin/main and check shared history")

    seen = set()
    revisions = git("rev-list", BASE + "..HEAD").splitlines()
    for rev in revisions or [b"HEAD"]:
        yield git("show", "-s", "--format=%B", rev)
        for row in git("ls-tree", "-rz", rev).split(b"\0"):
            if not row:
                continue
            meta, name = row.split(b"\t", 1)
            _, kind, oid = meta.split()
            if kind != b"blob":
                raise SystemExit("FAIL: unsupported Git tree entry")
            yield name
            if oid not in seen:
                seen.add(oid)
                yield git("cat-file", "blob", oid)

    tracked = set()
    for row in git("ls-files", "--stage", "-z").split(b"\0"):
        if not row:
            continue
        meta, name = row.split(b"\t", 1)
        mode, oid, stage = meta.split()
        if stage != b"0" or mode == b"160000":
            raise SystemExit("FAIL: unresolved index or submodule")
        tracked.add(name)
        yield name
        if oid not in seen:
            seen.add(oid)
            yield git("cat-file", "blob", oid)

    for name in sorted(tracked):
        try:
            data = working_bytes(name)
        except FileNotFoundError:
            continue  # Unstaged deletion. Its index blob was checked above.
        yield data
    for name in git("ls-files", "--others", "--exclude-standard", "-z").split(b"\0"):
        if name:
            yield name
            yield working_bytes(name)


def secrets():
    scanner = Path(shutil.which("gitleaks")).resolve(strict=True)
    seen = set()
    # Only generated file names reach the scanner. The temporary directory
    # is private to this user, even though /dev/shm itself is shared.
    with tempfile.TemporaryDirectory(dir="/dev/shm", prefix="beecache-") as tmp:
        root = Path(tmp)
        for data in inputs():
            digest = hashlib.sha256(data).digest()
            if not data or digest in seen:
                continue
            seen.add(digest)
            (root / f"{len(seen)}.txt").write_bytes(data)
        if not seen:
            raise SystemExit("FAIL: empty scan")
        result = subprocess.run(
            [scanner, "dir", "--no-banner", "--redact=100",
             "--ignore-gitleaks-allow", "--exit-code=42", "."],
            cwd=root, env={}, stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL, timeout=300)
        if result.returncode == 42:
            raise SystemExit("FAIL: Gitleaks detected a potential secret (redacted)")
        if result.returncode:
            raise SystemExit("FAIL: Gitleaks could not complete the scan")
    print("PASS: Gitleaks history, index, working tree and new candidates", flush=True)


def dependencies():
    if not Path("deny.toml").is_file():
        raise SystemExit("FAIL: missing deny.toml")
    checks = ["advisories", "bans", "licenses", "sources"]
    result = subprocess.run(
        ["cargo-deny", "--config", "deny.toml", "--locked", "--workspace", "--all-features",
         "--format", "json", "check", "-D", "index-failure", *checks],
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=300)
    summary = {}
    for line in result.stdout.splitlines():
        try:
            event = json.loads(line)
        except ValueError:
            continue
        if event.get("type") == "diagnostic" and event["fields"].get("code") == "duplicate":
            print("WARN: duplicate crate versions. Inspect cargo tree --duplicates --target all.")
        if event.get("type") == "summary":
            summary = event["fields"]
    if not all(check in summary for check in checks):
        raise SystemExit("FAIL: incomplete cargo-deny result. Check config, lockfile and RustSec access.")
    for check in checks:
        stats = summary[check]
        print(f"{check}: {int(stats['errors'])} errors, {int(stats['warnings'])} warnings")
    if result.returncode or any(summary[k]["errors"] for k in checks):
        raise SystemExit("FAIL: cargo-deny policy or tool error")


if __name__ == "__main__":
    try:
        secrets()
        dependencies()
    except Exception:
        sys.exit("FAIL: security check incomplete (tool, file or Git error, details withheld)")
