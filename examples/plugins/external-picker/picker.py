#!/usr/bin/env python3
"""Captured-host paths and captured-screen links, never local filesystem guesses."""
import posixpath
import re
import shlex
import sys
from protocol import Dialogue, Stopped
from state import preferences, record_delivery

MAX_ITEMS = 128


def path_size(path):
    if not isinstance(path, str) or not path or "\0" in path:
        raise ValueError("invalid path")
    size = len(path.encode())
    if size > 1024:
        raise ValueError("path exceeds wire limit")
    return size


def validate_paths(value):
    paths = value["paths"]
    if not isinstance(paths, list) or len(paths) > MAX_ITEMS:
        raise ValueError("invalid bounded paths result")
    total = 0
    for path in paths:
        total += path_size(path)
    if total > 8192 or len(set(paths)) != len(paths):
        raise ValueError("paths exceed total limit or contain duplicates")
    if type(value["truncated"]) is not bool:
        raise ValueError("missing path truncation evidence")
    return paths


def captured_links(value):
    text = value["text"]
    if not isinstance(text, str) or len(text.encode()) > 8192:
        raise ValueError("invalid bounded screen text")
    if type(value["truncated"]) is not bool:
        raise ValueError("missing screen truncation evidence")
    links = []
    for match in re.finditer(r"https?://[^\s<>\"'\x00-\x20\x7f]+", text):
        # A clipped final URL is not a complete link. Never paste a guessed suffix.
        if value["truncated"] and match.end() == len(text):
            continue
        if match.group() not in links:
            links.append(match.group())
    return links[:MAX_ITEMS], value["truncated"] or len(links) > MAX_ITEMS


def read_choices(dialogue, mode, query):
    if mode == "link":
        value = dialogue.request("panes.read", {"effect": "read_screen"}, "screen")
        return captured_links(value)
    value = dialogue.request("paths.read", {"effect": "list_paths", "query": query}, "paths")
    paths = validate_paths(value)
    if mode == "project":
        # Wire paths have no repository/type metadata. Offer containing directories
        # of host search hits, without stat(), cwd inference, or claiming Git roots.
        paths = list(dict.fromkeys(posixpath.dirname(path) or "." for path in paths))
    return paths, value["truncated"]


def query_input(dialogue, mode, initial):
    value = dialogue.request("client.input", {"effect": "input", "title": "Search " + mode + " paths",
                                             "initial": initial}, "input")
    query = value["text"]
    if not isinstance(query, str) or len(query.encode()) > 1024 or "\0" in query:
        raise ValueError("path query must be at most 1024 UTF-8 bytes without NUL")
    preferences(dialogue.state, filter_text=query)
    return query


def display_label(text):
    return "".join(char if char.isprintable() else "�" for char in text)


def select(dialogue, mode, choices, truncated):
    rows = [{"id": str(i), "label": display_label(text), "detail": "Captured-scope result"}
            for i, text in enumerate(choices)]
    command = "Refresh captured screen" if mode == "link" else "Refine query"
    detail = "Results truncated; this is not a complete listing" if truncated else "Bounded captured-scope results"
    rows.append({"id": "refine", "label": command, "detail": detail})
    title = "Pick " + mode + (" — truncated results" if truncated else " — search results")
    result = dialogue.request("client.pick", {"effect": "pick", "title": title, "items": rows}, "pick")
    selected = result["id"]
    if selected not in {row["id"] for row in rows}:
        raise ValueError("invalid picker selection")
    return selected


def paste_selection(dialogue, mode, text):
    effect = {"effect": "paste", "text": shlex.quote(text)}
    entry = {"mode": mode, "invocation": str(dialogue.invocation), "target": dialogue.context["target"],
             "text": effect["text"]}
    try:
        value = dialogue.request("panes.paste", effect, "pasted")
    except Stopped as error:
        entry["result"] = error.result
        record_delivery(dialogue.state, entry)
        raise  # Unknown stays unknown; no completion, retry, or success counter.
    entry["result"] = {"status": "success", "value": value}
    record_delivery(dialogue.state, entry)


def run(dialogue, mode):
    settings = preferences(dialogue.state, counter="invoked")
    query = settings["filter"]
    for _ in range(8):
        if mode != "link":
            query = query_input(dialogue, mode, query)
        choices, truncated = read_choices(dialogue, mode, query)
        selected = select(dialogue, mode, choices, truncated)
        if selected == "refine":
            continue  # Explicit user intent, not a retry after failure/unknown delivery.
        paste_selection(dialogue, mode, choices[int(selected)])
        dialogue.complete("Selection pasted")
        return
    dialogue.complete("Search iteration limit reached; invoke again to continue")


def main():
    if len(sys.argv) != 2 or sys.argv[1] not in ("file", "project", "link"):
        raise ValueError("expected file, project or link")
    dialogue = Dialogue()
    try:
        run(dialogue, sys.argv[1])
    except Stopped as error:
        if error.status == "cancelled":
            dialogue.complete("Selection cancelled")
            return
        raise


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, TypeError, OSError, Stopped) as error:
        print(str(error), file=sys.stderr)
        sys.exit(1)
