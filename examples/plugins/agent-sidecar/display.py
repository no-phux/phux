#!/usr/bin/env python3
"""Shared preferences only; scoped session facts stay in the invoking picker."""
import os
from pathlib import Path
import signal
import threading
from state import read


def clean(value):
    return "".join(char for char in str(value or "") if char.isprintable())[:160]


def render(root):
    settings = read(root, "preferences.json", {"filter": "", "counts": {}})
    lines = ["Session agent context — preferences", "Filter: " + clean(settings["filter"]), ""]
    for key, count in sorted(settings["counts"].items()):
        lines.append(clean(key) + ": " + clean(count))
    lines.extend(["", "Live session facts appear only in the invoking client's picker.",
                  "Search panes; choose Refresh, Set filter, or Close context.",
                  "Preferences and counts are shared by this plugin, not a session.",
                  "Other clients' focus is unchanged."])
    return "\n".join(lines)


def main():
    stopped = threading.Event()
    signal.signal(signal.SIGTERM, lambda *_: stopped.set())
    signal.signal(signal.SIGINT, lambda *_: stopped.set())
    root = Path(os.environ["PHUX_PLUGIN_STATE"])
    while not stopped.is_set():
        print("\x1b[2J\x1b[H" + render(root), flush=True)
        stopped.wait(1)


if __name__ == "__main__":
    main()
