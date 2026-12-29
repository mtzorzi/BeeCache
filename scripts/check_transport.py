"""Private, disposable loopback fixtures. No credentials or PEM data in reports."""
from pathlib import Path
import secrets
import socket
import ssl
import subprocess
import tempfile

from harness import build, exchange, request, server


def rejected(binary, settings, marker):
    result = subprocess.run([binary], env={"BEECACHE_PORT": "0",
                            "BEECACHE_MANAGEMENT_ADDR": "127.0.0.1:0", **settings},
                            capture_output=True, timeout=5, check=False)
    if (not result.returncode or b'"failure"' not in result.stdout
            or marker in result.stdout + result.stderr):
        raise ValueError("expected sanitized startup failure")


def identity(directory, name):
    cert, key = directory / (name + ".crt"), directory / (name + ".key")
    subprocess.run(["openssl", "req", "-x509", "-newkey", "ec",
                    "-pkeyopt", "ec_paramgen_curve:P-256", "-nodes",
                    "-keyout", key, "-out", cert, "-days", "1",
                    "-subj", "/CN=localhost", "-addext", "subjectAltName=DNS:localhost"],
                   check=True, capture_output=True, timeout=10)
    return cert, key


def session(sock, secret):
    denied = b"-NOAUTH Authentication required.\r\n"
    failure = b"-WRONGPASS invalid username-password pair or user is disabled.\r\n"
    ping = request(b"PING")
    auth = request(b"AUTH", secret)
    wrong = request(b"AUTH", b"other", secret)
    wire = (ping + request(b"SET", b"k", b"x") + wrong +
            request(b"AUTH", b"default", secret) + request(b"GET", b"k") +
            wrong + ping + auth + ping)
    # Re-lock after a valid pipeline prefix and unlock again in the same write.
    wire += ping * 64 + wrong + ping + auth + ping * 64
    sock.sendall(wire[:7])
    exchange(sock, wire[7:], denied * 2 + failure + b"+OK\r\n$-1\r\n" +
             failure + denied + b"+OK\r\n+PONG\r\n" + b"+PONG\r\n" * 64 +
             failure + denied + b"+OK\r\n" + b"+PONG\r\n" * 64)

    # Cross the encoder retention limit, then re-lock before another read.
    value = b"\x00\xff\r\n" * 4096
    get = request(b"GET", b"protected")
    bulk = b"$16384\r\n" + value + b"\r\n"
    exchange(sock, request(b"SET", b"protected", value) + get + wrong +
             get + auth + get + ping,
             b"+OK\r\n" + bulk + failure + denied + b"+OK\r\n" + bulk + b"+PONG\r\n")


def main():
    binary = build()
    secret = secrets.token_hex(32)
    raw = secret.encode()
    with tempfile.TemporaryDirectory() as temp:
        directory = Path(temp)
        path = directory / "input"
        path.write_bytes(raw + b"\r\n")
        cert, key = identity(directory, "server")
        _, other = identity(directory, "other")
        supplied = {"BEECACHE_PASSWORD": secret}
        mounted = {"BEECACHE_PASSWORD_FILE": str(path)}
        tls = {"BEECACHE_TLS_CERT_FILE": str(cert), "BEECACHE_TLS_KEY_FILE": str(key)}
        for settings in ({"BEECACHE_PASSWORD": ""}, {**supplied, **mounted},
                         {"BEECACHE_TLS_CERT_FILE": str(cert)},
                         {"BEECACHE_TLS_KEY_FILE": str(key)},
                         {**tls, "BEECACHE_TLS_KEY_FILE": str(other)},
                         {**tls, "BEECACHE_TLS_CERT_FILE": str(path)}):
            rejected(binary, settings, raw)
        for password in (supplied, mounted):
            with server(binary, security=password) as addr:
                with socket.create_connection(addr, timeout=3) as first:
                    session(first, raw)
                    with socket.create_connection(addr, timeout=3) as second:
                        exchange(second, request(b"PING"), b"-NOAUTH Authentication required.\r\n")
        ctx = ssl.create_default_context(cafile=str(cert))
        with server(binary, security={**mounted, **tls}) as addr:
            with socket.create_connection(addr, timeout=3) as plain:
                plain.sendall(request(b"PING"))
                try:
                    if b"PONG" in plain.recv(128):
                        raise ValueError("unexpected plaintext response")
                except ConnectionResetError:
                    pass
            for client, name in [(ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT), "localhost"),
                                 (ctx, "wrong.invalid")]:
                with socket.create_connection(addr, timeout=3) as tcp:
                    try:
                        with client.wrap_socket(tcp, server_hostname=name):
                            raise ValueError("unexpected unverified TLS connection")
                    except ssl.SSLCertVerificationError:
                        pass
            for version in [ssl.TLSVersion.TLSv1_2, ssl.TLSVersion.TLSv1_3]:
                ctx.maximum_version = version
                ctx.minimum_version = version
                with socket.create_connection(addr, timeout=3) as tcp:
                    with ctx.wrap_socket(tcp, server_hostname="localhost") as sock:
                        session(sock, raw)
        with server(binary, security=tls) as addr:
            with socket.create_connection(addr, timeout=3) as tcp:
                with ctx.wrap_socket(tcp, server_hostname="localhost") as sock:
                    exchange(sock, request(b"PING"), b"+PONG\r\n")
    print("PASS: AUTH isolation, pipelines, TLS 1.2/1.3, trust, hostname and startup rejection")


if __name__ == "__main__":
    main()
