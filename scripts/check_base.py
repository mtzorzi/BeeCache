"""Read-only check for the official Rust multi-platform index."""
import json
import re
import urllib.request
from pathlib import Path


def verify(index, digest):
    platforms = {item["architecture"] for item in index["images"] if item["os"] == "linux"}
    if not {"amd64", "arm64"} <= platforms:
        raise SystemExit("FAIL: required native platforms missing")
    if not re.fullmatch("sha256:[0-9a-f]{64}", index["digest"]):
        raise SystemExit("FAIL: invalid registry digest")
    if digest != index["digest"]:
        raise SystemExit("REVIEW: upstream index changed to " + index["digest"])


def main():
    root = Path(__file__).resolve().parents[1]
    recipe = (root / "Containerfile").read_text()
    pin = re.match(r"# Rust base tag: ([0-9.]+-trixie)\n"
                   r"FROM docker\.io/library/rust@(sha256:[0-9a-f]{64}) AS base\n", recipe)
    if not pin:
        raise SystemExit("FAIL: expected a pinned official Rust index")
    tag, digest = pin.groups()
    url = "https://hub.docker.com/v2/repositories/library/rust/tags/" + tag
    with urllib.request.urlopen(url, timeout=30) as response:
        verify(json.load(response), digest)
    print("PASS: official Rust", tag, digest, "linux/amd64 + linux/arm64")


if __name__ == "__main__":
    main()
