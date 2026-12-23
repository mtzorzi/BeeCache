"""Offline negative controls. Run after a successful real local gate."""
import json
import os
from pathlib import Path
import secrets
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
# Generated at runtime, never a real credential or a checked-in token.
CANARY = b"gh" + b"p_" + secrets.token_hex(18).encode()


def invoke(path, *cmd, env=None):
    result = subprocess.run(cmd, cwd=path, env=env, stdout=subprocess.PIPE,
                            stderr=subprocess.STDOUT, timeout=120)
    if CANARY in result.stdout:
        raise AssertionError("synthetic value disclosed in gate output")
    return result


class SecretControls(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name) / "repo"
        self.root.mkdir()
        self.git("init", "-q", "-b", "main")
        (self.root / "tracked").write_text("clean\n")
        self.git("add", "tracked")
        self.git("commit", "-qm", "fixture baseline")
        self.git("update-ref", "refs/remotes/origin/main", "HEAD")
        self.git("switch", "-qc", "task")
        (self.root / "scripts").mkdir()
        for name in ("security.sh", "security.py", "check-local.sh", "check.sh"):
            shutil.copy(ROOT / "scripts" / name, self.root / "scripts")

    def git(self, *args):
        result = invoke(self.root, "git", "-c", "user.name=Fixture",
                        "-c", "user.email=fixture@example.invalid", "-c", "commit.gpgsign=false",
                        "-c", "core.hooksPath=/dev/null", *args)
        self.assertEqual(result.returncode, 0)

    def blocked(self, marker, env=None):
        result = invoke(self.root, "/bin/bash", "scripts/check-local.sh", env=env)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(marker, result.stdout)

    def test_removed_in_later_commit(self):
        file = self.root / "tracked"
        file.write_bytes(CANARY)
        self.git("commit", "-qam", "seed")
        file.write_text("clean\n")
        self.git("commit", "-qam", "restore")
        self.blocked(b"Gitleaks detected")

    def test_staged_but_worktree_clean(self):
        file = self.root / "tracked"
        file.write_bytes(CANARY)
        self.git("add", "tracked")
        file.write_text("clean\n")
        self.blocked(b"Gitleaks detected")

    def test_unstaged(self):
        (self.root / "tracked").write_bytes(CANARY)
        self.blocked(b"Gitleaks detected")

    def test_new_and_inline_suppression(self):
        (self.root / "new file\n.txt").write_bytes(CANARY + b" # gitleaks:allow\n")
        self.blocked(b"Gitleaks detected")

    def test_external_link_and_ignored_file(self):
        external = self.root.parent / "outside"
        external.write_bytes(CANARY)
        (self.root / "link").symlink_to(external)
        (self.root / ".gitignore").write_text(".env\n")
        (self.root / ".env").write_bytes(CANARY)
        # Run only the real scanner. This fixture deliberately has no Cargo workspace.
        code = "import runpy; runpy.run_path('scripts/security.py')['secrets']()"
        result = invoke(self.root, sys.executable, "-I", "-c", code)
        self.assertEqual(result.returncode, 0)
        self.assertIn(b"PASS: Gitleaks", result.stdout)

    def test_missing_base(self):
        self.git("update-ref", "-d", "refs/remotes/origin/main")
        self.blocked(b"fetch origin/main")

    def test_scanner_execution_failure(self):
        binary = self.root.parent / "gitleaks"
        binary.write_text('#!/bin/sh\nif [ "$1" = version ]; then echo 8.30.1; else exit 7; fi\n')
        binary.chmod(0o700)
        env = dict(os.environ, PATH=str(binary.parent) + os.pathsep + os.environ["PATH"])
        self.blocked(b"Gitleaks could not complete", env)
        binary.write_text("#!/bin/sh\necho 0.0.0\n")
        self.blocked(b"expected Gitleaks 8.30.1", env)
        binary.write_text("#!/bin/sh\necho 8.30.1\nexit 3\n")
        self.blocked(b"expected Gitleaks 8.30.1", env)

    def test_missing_tools(self):
        tools = {"bash", "dirname", "python3", "git", "cargo", "cargo-deny", "gitleaks"}
        for omitted in ("gitleaks", "cargo-deny", "cargo", "git", "python3"):
            with self.subTest(omitted=omitted):
                folder = self.root.parent / omitted
                folder.mkdir()
                for name in tools - {omitted}:
                    (folder / name).symlink_to(shutil.which(name))
                self.blocked(b"missing required tool " + omitted.encode(),
                             dict(os.environ, PATH=str(folder)))


class DependencyControls(unittest.TestCase):
    def test_policy(self):
        # Change only generated metadata. No vulnerable code is fetched or run.
        raw = invoke(ROOT, "cargo", "metadata", "--locked", "--offline", "--format-version", "1")
        self.assertEqual(raw.returncode, 0)
        for check, code in (("advisories", "vulnerability"), ("bans", "banned"),
                            ("licenses", "rejected"), ("sources", "source-not-allowed"),
                            ("git", "source-not-allowed")):
            with self.subTest(check=check), tempfile.TemporaryDirectory() as tmp:
                graph = json.loads(raw.stdout)
                crate = next(p for p in graph["packages"] if p["name"] == "bytes")
                old = crate["id"]
                if check == "advisories":
                    crate.update(name="time", version="0.1.44")
                    for package in graph["packages"]:
                        for dep in package["dependencies"]:
                            if dep["name"] == "bytes":
                                dep["req"] = "^0.1.44"
                elif check == "sources":
                    crate["source"] = "registry+https://registry.invalid/index"
                elif check == "git":
                    crate["source"] = "git+https://example.invalid/fixture#" + "a" * 40
                    check = "sources"
                elif check == "bans":
                    crate["name"] = "chashmap"
                else:
                    crate["license"] = "LicenseRef-Fixture"
                new = "{source}#{name}@{version}".format(**crate)
                path = Path(tmp) / "metadata.json"
                path.write_text(json.dumps(graph).replace(old, new))
                result = invoke(ROOT, "cargo-deny", "--offline", "--format", "json",
                                "--metadata-path", path, "check", check)
                self.assertNotEqual(result.returncode, 0)
                events = [json.loads(line) for line in result.stdout.splitlines()]
                self.assertTrue(any(e["fields"].get("code") == code and
                                    e["fields"].get("severity") == "error" for e in events))


if __name__ == "__main__":
    if any(k in os.environ for k in ("GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE")):
        sys.exit("Unset Git overrides before running isolated fixtures")
    unittest.main(verbosity=2)
