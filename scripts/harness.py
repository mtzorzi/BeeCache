"""Exercise a private release build over loopback. Requires Linux and Python 3.10+."""
import argparse
import hashlib
import http.client
import json
import math
import os
import platform
import select
import signal
import socket
import subprocess
import time
from contextlib import contextmanager
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def output(*args):
    return subprocess.check_output(args, cwd=ROOT, text=True).strip()


def build():
    messages = output("cargo", "build", "--locked", "--release", "--workspace",
                      "--message-format=json-render-diagnostics")
    for line in messages.splitlines():
        artifact = json.loads(line)
        if (artifact.get("executable") and artifact["target"]["name"] == "beecache"
                and "bin" in artifact["target"]["kind"]):
            return Path(artifact["executable"])
    raise RuntimeError("Cargo did not report the server executable")


@contextmanager
def server(binary, *, security=None):
    # Never send developer credentials to a test process.
    env = {k: v for k, v in os.environ.items()
           if not k.startswith(("BEECACHE_PASSWORD", "BEECACHE_TLS_"))}
    with subprocess.Popen([binary], cwd=ROOT, stdout=subprocess.PIPE, bufsize=0,
                          env={**env, **(security or {}), "BEECACHE_PORT": "0",
                               "BEECACHE_MANAGEMENT_ADDR": "127.0.0.1:0"}) as child:
        try:
            deadline = time.monotonic() + 5
            while True:
                remaining = deadline - time.monotonic()
                if remaining <= 0 or not select.select([child.stdout], [], [], remaining)[0]:
                    raise TimeoutError("server startup timed out")
                line = child.stdout.readline(4096)
                if not line:
                    raise RuntimeError("server failed before announcing its listener")
                event = json.loads(line)
                if event["event"] == "listening":
                    break
            host, port = event["fields"]["resp"].rsplit(":", 1)
            if host != "127.0.0.1" or child.poll() is not None:
                raise RuntimeError("expected a live loopback listener")
            yield (host, int(port))
            management = event["fields"]["management"]
            if not management.startswith("127.0.0.1:"):
                raise ValueError("management listener escaped loopback")
            check_management(management)
        finally:
            if child.poll() is None:
                child.send_signal(signal.SIGINT)
            try:
                code = child.wait(timeout=5)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait()
                raise
        if code:
            raise RuntimeError(f"server exited with status {code}")


def check_management(address):
    deadline = time.monotonic() + 6
    while True:
        for path in ("/healthz", "/readyz", "/metrics"):
            conn = http.client.HTTPConnection(address, timeout=2)
            try:
                conn.request("GET", path)
                response = conn.getresponse()
                body = response.read()
            finally:
                conn.close()
            if response.status == 503 and path != "/healthz":
                break
            if response.status != 200:
                raise ValueError("unexpected management status")
        else:
            if b"beecache_command_duration_seconds_bucket" in body and any(
                    line.startswith(b"beecache_commands_total{") and
                    not line.endswith(b"} 0") for line in body.splitlines()):
                return
        if time.monotonic() >= deadline:
            raise TimeoutError("expected ready endpoint and published commands")
        time.sleep(0.1)


def request(*args):
    return b"*%d\r\n" % len(args) + b"".join(
        b"$%d\r\n" % len(arg) + arg + b"\r\n" for arg in args)


def receive(sock, size):
    reply = bytearray()
    while len(reply) < size:
        chunk = sock.recv(size - len(reply))
        if not chunk:
            raise EOFError("server closed before completing the reply")
        reply.extend(chunk)
    return reply


def exchange(sock, wire, expected):
    sock.sendall(wire)
    if receive(sock, len(expected)) != expected:
        raise ValueError("unexpected RESP2 reply")


def smoke(endpoint):
    key = b"\x00\xff\r\n"
    with socket.create_connection(endpoint, timeout=3) as first:
        exchange(first, request(b"PING"), b"+PONG\r\n")
        exchange(first, request(b"SET", key, b"\xff\x00"), b"+OK\r\n")
        with socket.create_connection(endpoint, timeout=3) as second:
            pipeline = b"".join(request(op, key) for op in
                                (b"GET", b"EXISTS", b"DEL", b"GET"))
            exchange(second, pipeline, b"$2\r\n\xff\x00\r\n:1\r\n:1\r\n$-1\r\n")
            # Both clients submit before we read either reply. Both replies are five bytes.
            first.sendall(request(b"SET", key, b"A", b"NX", b"PX", b"60000"))
            second.sendall(request(b"SET", key, b"B", b"EX", b"60", b"NX"))
            replies = receive(first, 5), receive(second, 5)
            if sorted(replies) != [b"$-1\r\n", b"+OK\r\n"]:
                raise ValueError("expected a single NX winner")
            winner = b"A" if replies[0] == b"+OK\r\n" else b"B"
            exchange(second, request(b"GET", key), b"$1\r\n" + winner + b"\r\n")
            exchange(first, request(b"SET", key, b"", b"XX"), b"+OK\r\n")
            exchange(second, request(b"PTTL", key), b":-1\r\n")
            exchange(second, request(b"DEL", key), b":1\r\n")
            exchange(first, request(b"SET", key, b"x", b"XX"), b"$-1\r\n")
        exchange(first, request(b"EXISTS", key), b":0\r\n")
        exchange(first, request(b"SET", key, b"", b"PX", b"60000"), b"+OK\r\n")
        exchange(first, request(b"PERSIST", key), b":1\r\n")
        exchange(first, request(b"TTL", key), b":-1\r\n")
        exchange(first, request(b"EXPIRE", key, b"0"), b":1\r\n")
        exchange(first, request(b"PTTL", key), b":-2\r\n")
        # Duplicate keys always share one owner, even with randomized routing.
        wire = (request(b"MSET", key, b"old", key, b"\xff") +
                request(b"MGET", key, key) + request(b"EXISTS", key, key) +
                request(b"DEL", key, key) + request(b"PING"))
        first.sendall(wire[:5])
        exchange(first, wire[5:], b"+OK\r\n*2\r\n$1\r\n\xff\r\n$1\r\n\xff\r\n:2\r\n:1\r\n+PONG\r\n")
        first.shutdown(socket.SHUT_WR)
        if first.recv(1):
            raise ValueError("unexpected trailing response")


def benchmark(endpoint, count, warmup):
    wire, expected = request(b"PING"), b"+PONG\r\n"
    samples = []
    with socket.create_connection(endpoint, timeout=3) as sock:
        for _ in range(warmup):
            exchange(sock, wire, expected)
        start = time.perf_counter_ns()
        for _ in range(count):
            before = time.perf_counter_ns()
            exchange(sock, wire, expected)
            samples.append(time.perf_counter_ns() - before)
        elapsed = time.perf_counter_ns() - start
    samples.sort()
    return {
        "workload": "RESP2 PING", "clients": 1, "pipeline_depth": 1,
        "requests": count, "warmup": warmup, "elapsed_ns": elapsed,
        "requests_per_second": count * 1_000_000_000 / elapsed,
        "round_trip_ns": {f"p{p}": samples[math.ceil(p * count / 100) - 1]
                          for p in (50, 95, 99)},
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    modes = parser.add_subparsers(dest="mode", required=True)
    modes.add_parser("smoke")
    bench = modes.add_parser("bench")
    bench.add_argument("--requests", type=int, default=1000)
    bench.add_argument("--warmup", type=int, default=100)
    args = parser.parse_args()
    if args.mode == "bench" and not (1 <= args.requests <= 1_000_000
                                    and 0 <= args.warmup <= 1_000_000):
        parser.error("expected 1..1000000 requests and 0..1000000 warmup requests")
    binary = build()
    with server(binary) as endpoint:
        smoke(endpoint)
        if args.mode == "bench":
            result = benchmark(endpoint, args.requests, args.warmup)
    if args.mode == "smoke":
        print("PASS: release binary, RESP2, two clients, conditional SET, binary pipeline, shutdown")
        return
    result.update(
        schema=1, timestamp=datetime.now(timezone.utc).isoformat(),
        revision=output("git", "rev-parse", "HEAD"),
        dirty=bool(output("git", "status", "--porcelain")),
        binary_sha256=hashlib.sha256(binary.read_bytes()).hexdigest(),
        kernel=platform.release(), arch=platform.machine(),
        available_cpus=len(os.sched_getaffinity(0)), python=platform.python_version(),
        rustc=output("rustc", "-V"), profile="release",
    )
    directory = ROOT / "target" / "harness"
    directory.mkdir(parents=True, exist_ok=True)
    path = directory / f"ping-{time.time_ns()}.json"
    with path.open("x") as report:
        json.dump(result, report, indent=2)
    print(path)


if __name__ == "__main__":
    main()
