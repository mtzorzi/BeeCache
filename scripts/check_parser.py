"""Exercise framing and connection isolation against a private release binary."""
import socket

from harness import build, exchange, receive, request, server

FRAME = 1 << 20
PING = request(b"PING")
PONG = b"+PONG\r\n"


def closed_after(endpoint, wire, error):
    with socket.create_connection(endpoint, timeout=5) as client:
        client.sendall(wire)
        client.shutdown(socket.SHUT_WR)
        if receive(client, len(error)) != error or client.recv(1):
            raise ValueError("expected one framing error followed by EOF")


def main():
    with server(build()) as endpoint:
        key = b"\x00\r\n\xff"
        value = bytes(range(256)) * 40
        put = request(b"SET", key, value)
        with socket.create_connection(endpoint, timeout=5) as writer, \
                socket.create_connection(endpoint, timeout=5) as reader:
            # An incomplete write must not block or modify a separate session.
            writer.sendall(put[:-1])
            exchange(reader, request(b"GET", key), b"$-1\r\n")
            exchange(writer, put[-1:] + PING, b"+OK\r\n" + PONG)
            exchange(reader, request(b"GET", key),
                     b"$%d\r\n" % len(value) + value + b"\r\n")
            exchange(reader, request(b"EXISTS", *([key] * 15)), b":15\r\n")
            # Exactly 1 MiB, then a second frame on the same connection.
            payload = b"x" * (FRAME - len(request(b"PING", b"")) - 6)
            frame = request(b"PING", payload)
            if len(frame) != FRAME:
                raise ValueError("incorrect test frame size")
            exchange(reader, frame + PING, b"$%d\r\n" % len(payload) + payload + b"\r\n" + PONG)

        closed_after(endpoint, put[:-1], b"-ERR truncated request\r\n")
        for wire in (b"*17\r\n", b"*2\r\n$4\r\nPING\r\n$%d\r\n" % (len(payload) + 1),
                     b"*1\r\n$-1\r\n", b"*0\r\n" + request(b"DEL", key)):
            closed_after(endpoint, wire, b"-ERR protocol error\r\n")
        with socket.create_connection(endpoint, timeout=5) as fresh:
            exchange(fresh, request(b"EXISTS", key) + PING, b":1\r\n" + PONG)
    print("PASS: RESP2 binary isolation, exact limits, pipeline reset, framing errors and EOF")


if __name__ == "__main__":
    main()
