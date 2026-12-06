"""Private durable data; never write into the replaceable package tree."""
from contextlib import contextmanager
import fcntl
import json
import os
from pathlib import Path
import tempfile

MAX_STATE = 262144


def read(root, name, default):
    try:
        with (root / name).open("rb") as source:
            data = source.read(MAX_STATE + 1)
    except FileNotFoundError:
        return default
    if len(data) > MAX_STATE:
        raise ValueError("example state exceeds limit")
    return json.loads(data)


def publish(root, name, value):
    data = json.dumps(value, ensure_ascii=True).encode()
    if len(data) > MAX_STATE:
        raise ValueError("example state exceeds limit")
    fd, temporary = tempfile.mkstemp(prefix=".pending-", dir=root)
    try:
        with os.fdopen(fd, "wb") as output:
            output.write(data)
            output.flush()
            os.fsync(output.fileno())
        os.replace(temporary, root / name)
        directory = os.open(root, os.O_RDONLY)
        try:
            os.fsync(directory)
        finally:
            os.close(directory)
    finally:
        Path(temporary).unlink(missing_ok=True)


@contextmanager
def locked(root):
    root.mkdir(mode=0o700, parents=True, exist_ok=True)
    with (root / "preferences.lock").open("a+b") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        yield


def preferences(root, counter=None, filter_text=None):
    with locked(root):
        value = read(root, "preferences.json", {"version": 1, "filter": "", "counts": {}})
        if value.get("version") != 1:
            raise ValueError("unsupported example preferences version")
        if counter is not None:
            counts = value["counts"]
            counts[counter] = counts.get(counter, 0) + 1
        if filter_text is not None:
            value["filter"] = filter_text[:128]
        publish(root, "preferences.json", value)
        return value


def record_delivery(root, entry):
    """One typed outcome, including unknown, without changing its admission status."""
    with locked(root):
        value = read(root, "preferences.json", {"version": 1, "filter": "", "counts": {}})
        if value.get("version") != 1:
            raise ValueError("unsupported example preferences version")
        counts = value["counts"]
        counts["attempted"] = counts.get("attempted", 0) + 1
        counter = {"success": "pasted", "unknown_delivery": "unknown"}.get(entry["result"]["status"], "failed")
        counts[counter] = counts.get(counter, 0) + 1
        entries = value.setdefault("deliveries", [])
        entries.append(entry)
        value["deliveries"] = entries = entries[-16:]
        while len(entries) > 1 and len(json.dumps(value).encode()) > MAX_STATE:
            entries.pop(0)
        publish(root, "preferences.json", value)
