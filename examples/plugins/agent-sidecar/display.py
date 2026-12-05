#!/usr/bin/env python3
"""Render only this invocation's courier; never a shared latest-session file."""
import os
from pathlib import Path
import signal
import sys
import threading
from presentation import clean, render as render_context
from state import read


def render(invocation, state):
    context = render_context(invocation)
    settings = read(state, "preferences.json", {"filter": "", "counts": {}})
    lines = [context, "", "Plugin-wide filter: " + clean(settings["filter"])]
    for key, count in sorted(settings["counts"].items())[:16]:
        lines.append(clean(key) + ": " + clean(count))
    lines.append("Search, focus, filter, refresh or close with the invoking client's picker.")
    return "\n".join(lines)


def frame(invocation, state):
    try:
        return render(invocation, state)
    except FileNotFoundError:
        if not invocation.is_dir():
            return None
        return "Waiting for this invocation's captured session snapshot"


def main():
    stopped = threading.Event()
    signal.signal(signal.SIGTERM, lambda *_: stopped.set())
    signal.signal(signal.SIGINT, lambda *_: stopped.set())
    if "PHUX_PLUGIN_INVOCATION" not in os.environ:
        print("This pane needs the Session agent context action's invocation courier; invoke that action.", file=sys.stderr)
        sys.exit(2)
    invocation = Path(os.environ["PHUX_PLUGIN_INVOCATION"])
    if not invocation.is_absolute():
        raise ValueError("invocation path must be supplied as an absolute host path")
    state = Path(os.environ["PHUX_PLUGIN_STATE"])
    while not stopped.is_set() and invocation.is_dir():
        text = frame(invocation, state)
        if text is None or not invocation.is_dir():
            return
        print("\x1b[2J\x1b[H" + text, flush=True)
        stopped.wait(0.2)


if __name__ == "__main__":
    main()
