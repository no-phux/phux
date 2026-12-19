"""phux network plugin v1: hand connected TCP sockets to the host."""
import array
import json
import socket


def send(control, status, **fields):
    control.send(json.dumps(dict(status=status, **fields)).encode())


def address(pair):
    host, port = pair[:2]
    return f"[{host}]:{port}" if ":" in host else f"{host}:{port}"


def handoff(control, stream):
    packet = dict(status="connected", peer=address(stream.getpeername()), ack=True)
    rights = array.array("i", [stream.fileno()])
    control.sendmsg([json.dumps(packet).encode()],
                    [(socket.SOL_SOCKET, socket.SCM_RIGHTS, rights)])
    if json.loads(control.recv(4096)) != {"status": "received"}:
        raise ValueError("missing handoff acknowledgement")


def direct(host, port):
    return socket.create_connection((host, port), timeout=8)


def run(dial, listen=False):
    with socket.socket(fileno=0) as control:
        control.setblocking(True)
        try:
            request = json.loads(control.recv(4096))
            if request["version"] != 1 or request["transport"] != "ws":
                raise ValueError("unsupported request")
            host, port = request["host"], request["port"]
            if request["direction"] == "dial":
                with dial(host, port) as stream:
                    handoff(control, stream)
                return
            if not listen or request["direction"] != "listen":
                raise ValueError("unsupported direction")
            family = socket.AF_INET6 if ":" in host else socket.AF_INET
            with socket.create_server((host, port), family=family) as server:
                send(control, "bound", local=address(server.getsockname()))
                while True:
                    stream, _ = server.accept()
                    with stream:
                        handoff(control, stream)
        except (OSError, ValueError, KeyError) as error:
            send(control, "refused", reason=str(error))


if __name__ == "__main__":
    run(direct, listen=True)
