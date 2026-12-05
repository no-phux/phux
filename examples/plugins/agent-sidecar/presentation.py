"""Bounded, sanitized, per-invocation data courier. Contains no admission tokens."""
import json
from state import publish

MAX_SNAPSHOT = 32768  # Below the host's 65536-byte presentation recommendation.
MAX_ROWS = 64
ROW_BUDGET = 24576


def clean(value, limit=128):
    return "".join(char for char in str(value or "")[:1024] if char.isprintable())[:limit]


def bounded_rows(panes):
    rows = []
    size = 0
    for pane in panes[:MAX_ROWS]:
        row = {key: clean(pane.get(key)) for key in ("pane", "title", "cwd", "agent", "state")}
        size += len(json.dumps(row).encode())
        if size > ROW_BUDGET:
            break
        rows.append(row)
    return rows


def write_snapshot(root, context, facts):
    target = context.get("target", {})
    captured = facts.get("captured") or {}
    rows = bounded_rows(facts["panes"])
    snapshot = {"version": 1, "session": clean(target.get("session_name") or target.get("session")),
                "host": clean(target.get("host")), "captured": clean(captured.get("pane")),
                "panes": rows, "truncated": len(rows) < len(facts["panes"])}
    if len(json.dumps(snapshot).encode()) > MAX_SNAPSHOT:
        raise ValueError("presentation snapshot exceeds bound")
    # Never mkdir: the host owns this exact ephemeral directory. Recreating a
    # retired courier could revive stale UI or leave unowned scratch state.
    publish(root, "context.json", snapshot)


def read_snapshot(root):
    with (root / "context.json").open("rb") as source:
        data = source.read(MAX_SNAPSHOT + 1)
    if len(data) > MAX_SNAPSHOT:
        raise ValueError("presentation snapshot exceeds bound")
    snapshot = json.loads(data)
    if snapshot.get("version") != 1:
        raise ValueError("unsupported presentation snapshot version")
    if len(snapshot["panes"]) > MAX_ROWS:
        raise ValueError("too many presentation rows")
    return snapshot


def render(root):
    value = read_snapshot(root)
    lines = ["Captured session agents", "Session: " + clean(value["session"]),
             "Host: " + clean(value["host"]), "Captured pane: " + clean(value["captured"]), ""]
    for pane in value["panes"]:
        lines.append(" | ".join(clean(pane.get(key)) for key in ("pane", "title", "agent", "state", "cwd")))
    if value["truncated"]:
        lines.append("Panel rows truncated; use the captured-session picker to search.")
    lines.append("Snapshot from this invocation only; choose Refresh captured session to update.")
    return "\n".join(lines)
