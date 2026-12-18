"""List existing Thermite ops consoles by management SSH alias."""

import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import re
import selectors
import subprocess
import time


COMMAND = "/usr/local/bin/phux --socket /run/phux-ops/server.sock ls --json ops"
MAX_LISTING = 1024 * 1024
STATES = ("dormant", "starting", "running", "stopping", "completed", "failed", "lost", "abandoned")


def alias(value):
    if not re.fullmatch(r"[A-Za-z](?:[A-Za-z0-9-]{0,61}[A-Za-z0-9])?", value):
        raise argparse.ArgumentTypeError("expected a single management SSH alias")
    return value


def count(value):
    if type(value) is not int or not 0 <= value <= 0xFFFFFFFF:
        raise ValueError
    return value


def summary(data):
    listing = json.loads(data)
    session, = listing["sessions"]
    if listing["schema_version"] != 4 or session["name"] != "ops":
        raise ValueError
    # Titles, paths, record keys and diagnostics are private to the host.
    return {
        "windows": count(session["windows"]),
        "attached_clients": count(session["attached_clients"]),
        "members": count(session["members"]),
        "exec": {state: count(session["exec"][state]) for state in STATES},
    }


def read_listing(process, deadline):
    data = bytearray()
    with selectors.DefaultSelector() as selector:
        selector.register(process.stdout, selectors.EVENT_READ)
        while len(data) <= MAX_LISTING:
            remaining = deadline - time.monotonic()
            if remaining <= 0 or not selector.select(remaining):
                raise TimeoutError
            chunk = process.stdout.read1(65536)
            if not chunk:
                return data
            data.extend(chunk)
    raise ValueError("oversized listing")


def fetch(host, timeout):
    deadline = time.monotonic() + timeout
    command = ["ssh", "-T", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes",
               "-oClearAllForwardings=yes", "-a", "-x", "--", f"phuxops@{host}", COMMAND]
    with subprocess.Popen(command, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                          stderr=subprocess.DEVNULL) as process:
        try:
            data = read_listing(process, deadline)
            if process.wait(timeout=deadline - time.monotonic()):
                raise OSError("ssh failed")
            return data
        finally:
            if process.poll() is None:
                process.kill()


def inspect_host(host, timeout=10):
    try:
        return {"host": host, "ops": summary(fetch(host, timeout))}
    except (TimeoutError, subprocess.TimeoutExpired):
        return {"host": host, "error": "timeout"}
    except OSError:
        return {"host": host, "error": "ssh_or_command_failed"}
    except (ValueError, KeyError, TypeError, RecursionError):
        return {"host": host, "error": "invalid_listing"}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("hosts", nargs="+", type=alias)
    args = parser.parse_args()
    with ThreadPoolExecutor(max_workers=8) as pool:
        hosts = list(pool.map(inspect_host, dict.fromkeys(args.hosts)))
    print(json.dumps({"hosts": hosts}))
    return int(any("error" in row for row in hosts))


if __name__ == "__main__":
    raise SystemExit(main())
