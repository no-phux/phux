#!/usr/bin/env python3
r"""Issue an offline batch with Python 3.9+; never deliver or execute it.

python3 fleet_schedule.py --key PATH --issuer NAME --inventory FILE \
    --outbox PATH --expires-at UNIX < work.txt

Trusted inventory (up to 1 MiB): [{"target":"durableauthority","profile":"name",
"slots":2}]. Use distinct authorities, one profile and positive integer slots.
Feed 1..4096 unique nonzero 32-digit lowercase hex operation IDs, one per line.
Assignments rotate in inventory order, skipping exhausted origins. Capacity
and uniqueness apply to this batch only; callers must prevent cross-batch reuse.

Use a fresh outbox path under a trusted existing parent. $PHUX (default phux)
signs each <operation>.json via fleet assign; expiry is Unix seconds within
24 hours. Only consume batches with READY. Preserve incomplete directories
for inspection; never retry by signing the same operations again.
"""
import argparse
from collections import deque
import json
import os
from pathlib import Path
import re
import subprocess
import sys

MAX_WORK = 4096


def inventory_row(pairs):
    row = dict(pairs)
    if len(pairs) != 3 or set(row) != {"target", "profile", "slots"}:
        raise ValueError("expected exactly one target, profile and slots")
    for field in ("target", "profile"):
        if not isinstance(row[field], str) or not re.fullmatch(r"[A-Za-z0-9_.-]{1,80}", row[field]):
            raise ValueError(f"invalid {field}")
    if type(row["slots"]) is not int or row["slots"] <= 0:
        raise ValueError("expected positive integer slots")
    return row


def inventory(path):
    with path.open("rb") as source:
        data = source.read(1_048_577)
    if len(data) > 1_048_576:
        raise ValueError("inventory exceeds 1 MiB")
    rows = json.loads(data, object_pairs_hook=inventory_row)
    if not isinstance(rows, list) or not rows:
        raise ValueError("expected a nonempty inventory array")
    targets = set()
    profiles = set()
    for row in rows:
        if not isinstance(row, dict):
            raise ValueError("expected inventory records")
        targets.add(row["target"])
        profiles.add(row["profile"])
    if len(targets) != len(rows) or len(profiles) != 1:
        raise ValueError("expected unique targets and one profile")
    return deque(rows)


def schedule(origins, source):
    plan = {}
    while line := source.readline(35):
        operation = line.removesuffix(b"\n").removesuffix(b"\r").decode("ascii")
        if not re.fullmatch("[0-9a-f]{32}", operation) or operation == "0" * 32:
            raise ValueError("expected a nonzero lowercase 32-hex operation ID")
        if operation in plan:
            raise ValueError("duplicate operation")
        if not origins or len(plan) >= MAX_WORK:
            raise ValueError("batch exceeds available slots or work limit")
        origin = origins.popleft()
        plan[operation] = origin["target"], origin["profile"]
        origin["slots"] -= 1
        if origin["slots"]:
            origins.append(origin)
    if not plan:
        raise ValueError("empty batch")
    return plan


def sync_directory(path):
    fd = os.open(path, os.O_RDONLY | os.O_DIRECTORY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def publish(args, plan):
    outbox = args.outbox
    outbox.mkdir(mode=0o700)
    sync_directory(outbox.parent)
    for operation, (target, profile) in plan.items():
        command = [os.environ.get("PHUX", "phux"), "fleet", "assign",
                   "--key", args.key, "--issuer", args.issuer, "--target", target,
                   "--profile", profile, "--operation", operation, "--expires-at", str(args.expires_at)]
        with (outbox / f"{operation}.json").open("x+b") as output:
            subprocess.run(command, stdin=subprocess.DEVNULL, stdout=output, check=True, timeout=30)
            output.seek(0)
            data = output.read(4097)
            if len(data) > 4096:
                raise ValueError("invalid assignment size")
            envelope = json.loads(data)
            expected = dict(operation=operation, target=target, profile=profile,
                            issuer=args.issuer, expires=args.expires_at)
            if not isinstance(envelope, dict) or not envelope.get("signature"):
                raise ValueError("missing fleet signature")
            assignment = envelope.get("assignment")
            if not isinstance(assignment, dict) or not expected.items() <= assignment.items():
                raise ValueError("unexpected fleet assignment")
            os.fsync(output.fileno())
    sync_directory(outbox)
    (outbox / "READY").touch(mode=0o600, exist_ok=False)
    sync_directory(outbox)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--key", required=True)
    parser.add_argument("--issuer", required=True)
    parser.add_argument("--inventory", type=Path, required=True)
    parser.add_argument("--outbox", type=Path, required=True)
    parser.add_argument("--expires-at", type=int, required=True)
    args = parser.parse_args()
    os.umask(0o077)
    try:
        publish(args, schedule(inventory(args.inventory), sys.stdin.buffer))
    except (OSError, ValueError, RecursionError, subprocess.SubprocessError) as error:
        parser.exit(1, f"fleet_schedule: {error}\n")


if __name__ == "__main__":
    main()
