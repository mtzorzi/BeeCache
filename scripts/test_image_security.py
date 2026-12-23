"""Offline controls for image policy and weekly digest discovery."""
import contextlib
import io
import json
import re
import subprocess
import unittest
from pathlib import Path
from unittest.mock import patch

import check_base
import image_security as gate


class ImagePolicy(unittest.TestCase):
    def setUp(self):
        self.iid = "a" * 64
        self.db = {"valid": True, "built": "test"}
        self.vuln = {"id": "TEST-1", "severity": "Critical", "fix": {"state": "fixed"}}
        self.report = {
            "descriptor": {"version": gate.VERSION, "db": {"status": self.db}},
            "source": {"target": {"imageID": "sha256:" + self.iid}},
            "distro": {"name": "debian"},
            "matches": [{"vulnerability": self.vuln, "artifact": {"name": "example"}}],
        }

    def evaluate(self):
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            gate.evaluate(self.report, self.iid)
        return output.getvalue()

    def test_fixable(self):
        for severity in ("Critical", "High"):
            self.vuln["severity"] = severity
            with self.assertRaisesRegex(SystemExit, "fixable"):
                self.evaluate()

    def test_residual_visible(self):
        self.vuln["fix"]["state"] = "wont-fix"
        self.assertIn("Critical wont-fix 1", self.evaluate())

    def test_invalid_database(self):
        self.db["valid"] = False
        with self.assertRaisesRegex(SystemExit, "database"):
            self.evaluate()

    def test_wrong_image(self):
        self.iid = "b" * 64
        with self.assertRaisesRegex(SystemExit, "build ID"):
            self.evaluate()

    def exercise_promotion(self, scanner_error=False):
        tag = "localhost/beecache-dev:test"
        events = []

        def runtime(args, **kwargs):
            if args[1] == "build":
                self.assertNotIn("-t", args)
                self.assertNotIn(tag, args)
                args[args.index("--iidfile") + 1].write_text("sha256:" + self.iid)
            elif args[1] == "save":
                self.assertEqual(args[-1], self.iid)
            else:
                self.assertEqual(args, ["podman", "tag", self.iid, tag])
            events.append(args[1])

        def scanner(args, **kwargs):
            if args[1] == "version":
                return "Version: " + gate.VERSION
            events.append("scan")
            if scanner_error:
                raise subprocess.CalledProcessError(1, args)
            return json.dumps(self.report)

        with patch.object(Path, "is_file", return_value=True), \
                patch.object(subprocess, "run", side_effect=runtime), \
                patch.object(subprocess, "check_output", side_effect=scanner), \
                contextlib.redirect_stdout(io.StringIO()):
            if scanner_error:
                with self.assertRaises(subprocess.CalledProcessError):
                    gate.scan("podman", tag, "build")
            elif self.report["matches"]:
                with self.assertRaisesRegex(SystemExit, "fixable"):
                    gate.scan("podman", tag, "build")
            else:
                gate.scan("podman", tag, "build")
        return events

    def test_rejected_image_preserves_tag(self):
        self.assertEqual(self.exercise_promotion(), ["build", "save", "scan"])

    def test_scanner_failure_preserves_tag(self):
        self.assertEqual(self.exercise_promotion(True), ["build", "save", "scan"])

    def test_promote_only_verified_id(self):
        self.report["matches"] = []
        self.assertEqual(self.exercise_promotion(), ["build", "save", "scan", "tag"])

    def test_missing_tool(self):
        with patch.object(Path, "is_file", return_value=False):
            with self.assertRaisesRegex(SystemExit, "install-grype"):
                gate.scan("podman", "unused")

    def test_digest_and_platforms(self):
        root = Path(__file__).resolve().parents[1]
        config = json.loads((root / "renovate.json").read_text())
        self.assertFalse(config["automerge"])
        pattern = config["customManagers"][0]["matchStrings"][0]
        pin = re.search(pattern.replace("(?<", "(?P<"), (root / "Containerfile").read_text())
        digest = pin["currentDigest"]
        index = {"digest": digest, "images": [
            {"os": "linux", "architecture": arch} for arch in ("amd64", "arm64")]}
        check_base.verify(index, digest)
        with self.assertRaisesRegex(SystemExit, "changed"):
            check_base.verify(index, "sha256:" + self.iid)
        index["images"].pop()
        with self.assertRaisesRegex(SystemExit, "platforms"):
            check_base.verify(index, digest)


if __name__ == "__main__":
    unittest.main()
