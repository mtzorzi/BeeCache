"""Scan the exact local development build, without exporting the checkout."""
import collections
import json
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

VERSION = "0.124.0"


def require(ok, message):
    if not ok:
        raise SystemExit("FAIL: " + message)


def evaluate(report, image_id):
    desc = report["descriptor"]
    require(desc["version"] == VERSION and desc["db"]["status"]["valid"] is True,
            "unexpected scanner version or invalid database")
    require(report["source"]["target"]["imageID"] == "sha256:" + image_id,
            "scan does not match build ID")
    require(report["distro"]["name"] == "debian" and isinstance(report["matches"], list),
            "incomplete image report")
    counts = collections.Counter()
    blocked = set()
    residual = collections.defaultdict(set)
    for match in report["matches"]:
        vuln = match["vulnerability"]
        severity, state = vuln["severity"], vuln["fix"]["state"]
        require(severity in {"Critical", "High", "Medium", "Low", "Negligible", "Unknown"}
                and state in {"fixed", "not-fixed", "wont-fix", "unknown"},
                "unknown vulnerability classification")
        counts[severity, state] += 1
        if severity in {"High", "Critical"} and state == "fixed":
            blocked.add((severity, vuln["id"], match["artifact"]["name"]))
        elif severity in {"High", "Critical"}:
            residual[severity].add(vuln["id"])
    print("Grype", VERSION, "DB", desc["db"]["status"]["built"], "image", image_id[:12])
    for (severity, state), count in sorted(counts.items()):
        print(severity, state, count)
    for severity, ids in sorted(residual.items()):
        print(severity, "residual advisory IDs:", len(ids))
    for finding in sorted(blocked):
        print("BLOCK", *(re.sub(r"[^a-zA-Z0-9_./+-]", "?", item)[:120] for item in finding))
    require(not blocked, "fixable High/Critical vulnerabilities")
    print("PASS: no fixable High/Critical matches. Review residual findings.")


def scan(runtime, tag, *build):
    scanner = Path.home() / ".local/bin" / ("grype-" + VERSION)
    require(scanner.is_file(), "run ./scripts/install-grype.sh")
    with tempfile.TemporaryDirectory(prefix="beecache-scan-") as tmp:
        root = Path(tmp)
        # No user or project Grype config, ignore rules or registry credentials.
        env = dict(HOME=tmp, GRYPE_CHECK_FOR_APP_UPDATE="false",
                   GRYPE_DB_CACHE_DIR=str(Path.home() / ".cache/grype/db"),
                   GRYPE_DB_REQUIRE_UPDATE_CHECK="true", GRYPE_DB_VALIDATE_AGE="true",
                   GRYPE_DB_MAX_ALLOWED_BUILT_AGE="120h", GRYPE_DB_VALIDATE_BY_HASH_ON_START="true")
        version = subprocess.check_output([scanner, "version"], cwd=tmp, env=env, text=True)
        require(re.search(r"^Version:\s+" + re.escape(VERSION) + "$", version, re.M),
                "incorrect Grype version")
        context = root / "context"
        context.mkdir()
        shutil.copyfile("Containerfile", context / "Containerfile")
        iid = root / "iid"
        subprocess.run([runtime, *build, "--iidfile", iid, "."],
                       cwd=context, check=True)
        image_id = iid.read_text().strip().removeprefix("sha256:")
        require(re.fullmatch("[a-f0-9]{64}", image_id), "invalid build ID")
        archive = root / "image.tar"
        subprocess.run([runtime, "save", "-o", archive, image_id], check=True)
        report = subprocess.check_output(
            [scanner, "docker-archive:" + str(archive), "-o", "json", "-q"],
            cwd=tmp, env=env)
        evaluate(json.loads(report), image_id)
        # Only the immutable ID checked above may replace the working tag.
        subprocess.run([runtime, "tag", image_id, tag], check=True)
        print("Promoted", image_id, "to", tag)


if __name__ == "__main__":
    try:
        scan(*sys.argv[1:])
    except (OSError, ValueError, KeyError, TypeError, subprocess.CalledProcessError):
        sys.exit("FAIL: image build, export, scanner, database or report incomplete")
