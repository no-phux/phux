#!/usr/bin/env python3
"""Count pane states locally or reduce a round of disjoint child summaries."""
import argparse
import json
import os
import re
import subprocess
import sys

STATES = ("working", "blocked", "idle", "done", "unknown")
SCHEMA = "phux.example.pane-counts/v1"


def label(value):
    if not re.fullmatch(r"[A-Za-z0-9_.-]{1,80}", value):
        raise argparse.ArgumentTypeError("expected a short source or round identifier")
    return value


def empty(source, epoch):
    return dict(schema=SCHEMA, source=source, round=epoch, partial=False,
                leaves=0, states=dict.fromkeys(STATES, 0))


def leaf(source, epoch, listing, warnings=False):
    if listing["schema_version"] != 1 or not isinstance(listing["agents"], list):
        raise ValueError("invalid inventory")
    result = empty(source, epoch)
    result.update(leaves=1, partial=warnings)
    for pane in listing["agents"]:
        result["states"][pane["state"]] += 1
    return result


def local(source, epoch):
    # The CLI warns on stderr even when a degraded enumeration exits zero.
    run = subprocess.run([os.environ.get("PHUX", "phux"), "agent", "list", "--json"],
                         capture_output=True, timeout=30, check=True)
    return leaf(source, epoch, json.loads(run.stdout), bool(run.stderr.strip()))


def validate_counts(row):
    if not isinstance(row["states"], dict) or set(row["states"]) != set(STATES):
        raise ValueError("invalid states")
    for count in (row["leaves"], *row["states"].values()):
        if type(count) is not int or count < 0:
            raise ValueError("invalid count")
    if not row["leaves"] and (not row["partial"] or any(row["states"].values())):
        raise ValueError("invalid empty subtree")


def validate(row, epoch):
    if row["schema"] != SCHEMA or row["round"] != epoch:
        raise ValueError("wrong schema or round")
    if type(row["partial"]) is not bool:
        raise ValueError("invalid coverage")
    validate_counts(row)


def merge(source, epoch, children, lines):
    pending = set(children)
    if not pending or len(pending) != len(children) or source in pending:
        raise ValueError("expected distinct children")
    result = empty(source, epoch)
    for line in lines:
        row = json.loads(line)
        validate(row, epoch)
        pending.remove(row["source"])  # Reject duplicates and unexpected senders.
        result["leaves"] += row["leaves"]
        result["partial"] |= row["partial"]
        for state in STATES:
            result["states"][state] += row["states"][state]
    if pending:
        result["partial"] = True
        print("missing:", *sorted(pending), file=sys.stderr)
    return result


def records(stream):
    while line := stream.readline(4097):
        if len(line) > 4096:
            raise ValueError("oversized summary")
        yield line


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=label)
    parser.add_argument("round", type=label)
    parser.add_argument("children", nargs="*", type=label, help="merge JSON lines from these sources")
    args = parser.parse_args()
    try:
        if args.children:
            result = merge(args.source, args.round, args.children, records(sys.stdin.buffer))
        else:
            result = local(args.source, args.round)
    except (KeyError, TypeError, ValueError, OSError, subprocess.SubprocessError, RecursionError):
        print("inventory failed or invalid summary; refusing totals", file=sys.stderr)
        return 2
    print(json.dumps(result, separators=(",", ":")))
    return int(result["partial"])


if __name__ == "__main__":
    raise SystemExit(main())
