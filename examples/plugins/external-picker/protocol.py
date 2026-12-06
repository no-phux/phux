"""Only this example's bounded stdio dialogue, not a phux SDK or authority source."""
import json
import os
import sys
from pathlib import Path

MAX_FRAME = 65536


class Stopped(Exception):
    def __init__(self, status, reason, result=None):
        super().__init__(status + ": " + reason)
        self.status = status
        self.result = result if result is not None else {"status": status, "reason": reason}


def unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("duplicate host field: " + key)
        result[key] = value
    return result


def receive():
    line = sys.stdin.buffer.readline(MAX_FRAME + 2)
    if not line.endswith(b"\n") or len(line) > MAX_FRAME + 1:
        raise ValueError("missing or oversized host frame")
    frame = json.loads(line, object_pairs_hook=unique_object)
    if not isinstance(frame, dict):
        raise ValueError("host frame must be an object")
    return frame


def send(frame):
    encoded = json.dumps(frame, ensure_ascii=True, separators=(",", ":"))
    if len(encoded.encode()) > MAX_FRAME:
        raise ValueError("outgoing frame too large")
    print(encoded, flush=True)


def environment_path(hello, field, variable):
    path = Path(os.environ[variable])
    if not path.is_absolute() or path != Path(hello[field]):
        raise ValueError(variable + " must agree with the hello's absolute path")
    return path


class Dialogue:
    def __init__(self):
        hello = receive()
        if hello.get("type") != "hello" or hello.get("protocol") != "stdio-v1":
            raise ValueError("expected stdio-v1 hello")
        self.capabilities = hello["capabilities"]
        self.context = hello["context"]
        self.state = environment_path(hello, "state_path", "PHUX_PLUGIN_STATE")
        self.invocation = environment_path(hello, "invocation_path", "PHUX_PLUGIN_INVOCATION")
        if not self.invocation.is_dir() or self.invocation == self.state:
            raise ValueError("invocation courier must be a live, separate directory")
        self.next_id = 1

    def request(self, capability, effect, kind):
        if capability not in self.capabilities:
            raise Stopped("unsupported", capability)
        if self.next_id > 128:
            raise Stopped("refused", "example request budget exhausted")
        request_id = self.next_id
        self.next_id += 1
        send({"type": "request", "id": request_id, "effect": effect})
        reply = receive()
        if reply.get("type") != "reply" or type(reply.get("id")) is not int or reply.get("id") != request_id:
            raise ValueError("uncorrelated host reply")
        result = reply["result"]
        status = result["status"]
        if status != "success":
            raise Stopped(status, result.get("reason", "no reason supplied"), result=result)
        value = result["value"]
        if value.get("kind") != kind:
            raise ValueError("unexpected effect result kind")
        return value

    @staticmethod
    def complete(message):
        send({"type": "complete", "message": message})
