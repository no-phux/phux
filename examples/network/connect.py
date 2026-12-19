"""HTTP CONNECT through a trusted proxy, leaving target DNS to the proxy."""
import pathlib
import socket
import sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
from direct import address, run


def tunnel(host, port):
    authority = address((host, port))
    if not all(c.isascii() and (c.isalnum() or c in "[]:.-_") for c in authority):
        raise ValueError("invalid proxy destination")
    stream = socket.create_connection((sys.argv[1], int(sys.argv[2])), timeout=8)
    stream.sendall(f"CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n\r\n".encode())
    header = bytearray()
    while not header.endswith(b"\r\n\r\n"):
        byte = stream.recv(1)
        if not byte or len(header) >= 16384:
            raise ValueError("invalid CONNECT response")
        header.extend(byte)
    if header.split(b"\r\n", 1)[0].split()[:2] not in (
        [b"HTTP/1.1", b"200"], [b"HTTP/1.0", b"200"]
    ):
        raise ValueError("proxy refused CONNECT")
    return stream


if __name__ == "__main__":
    run(tunnel)
