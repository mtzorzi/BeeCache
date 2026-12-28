"""Bounded, offline RESP2 conformance campaign after locked dependency fetch."""
import os
from pathlib import Path
import re
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
TOOLCHAIN = "nightly-2026-11-25"
VERSION = "0.13.2"
RUNS = 20000


def run(*args, **kwargs):
    kwargs.setdefault("stdout", subprocess.PIPE)
    kwargs.setdefault("stderr", subprocess.PIPE)
    return subprocess.run(args, cwd=ROOT, check=True, timeout=300, **kwargs)


def main():
    version = run("cargo", "fuzz", "--version", stdout=subprocess.PIPE, text=True).stdout
    if version.strip() != f"cargo-fuzz {VERSION}":
        raise SystemExit(f"Install cargo-fuzz {VERSION} with --locked")
    run("cargo", "fmt", "--manifest-path", "fuzz/Cargo.toml", "--", "--check")
    run("cargo", "fetch", "--locked", "--manifest-path", "fuzz/Cargo.toml")
    run("cargo-deny", "--config", "deny.toml", "--manifest-path", "fuzz/Cargo.toml",
        "--locked", "check", "-D", "index-failure")
    lock = ROOT / "fuzz/Cargo.lock"
    before = lock.read_bytes()
    with tempfile.TemporaryDirectory() as temp:
        corpus = Path(temp) / "corpus"
        corpus.mkdir()
        for i, seed in enumerate((
            b"*1\r\n$4\r\nPING\r\n" * 2, b"*1\r\n$0\r\n\r\n",
            b"*2\r\n$3\r\nGET\r\n$3\r\n\0\r\n\r\n",
            b"*2\r\n$3\r\nGET\r\n$1\r\n", b"*0\r\n", b"*17\r\n",
            b"*1\r\n$-1\r\n", bytes(range(256)),
        )):
            (corpus / str(i)).write_bytes(seed)
        result = run("cargo", "+" + TOOLCHAIN, "fuzz", "run", "resp2", str(corpus),
                     "--", f"-runs={RUNS}", "-seed=18", "-max_len=4096",
                     "-timeout=5", "-rss_limit_mb=512", f"-artifact_prefix={temp}/",
                     env={**os.environ, "CARGO_NET_OFFLINE": "true"},
                     stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        if not re.search(rb"^Done " + str(RUNS).encode() + rb" runs in ", result.stdout, re.M):
            raise SystemExit("FAIL: incomplete RESP2 campaign")
    if lock.read_bytes() != before:
        raise SystemExit("FAIL: fuzz lockfile changed")
    print(f"PASS: {RUNS} RESP2 cases with {TOOLCHAIN} and cargo-fuzz {VERSION}")


if __name__ == "__main__":
    try:
        main()
    except (OSError, subprocess.SubprocessError) as error:
        raise SystemExit(f"FAIL: RESP2 gate ({type(error).__name__}), inspect locally") from None
