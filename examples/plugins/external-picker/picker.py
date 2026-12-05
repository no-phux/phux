#!/usr/bin/env python3
"""Captured-session picker. Never infer remote files from a local cwd."""
import json
import os
import re
import shlex
import sys
from protocol import Dialogue, Stopped
from state import preferences

MAX_ITEMS = 128


def session_links(facts):
    links = []
    for pane in facts.get("panes", [])[:256]:
        for url in re.findall(r"https?://[^\s<>\"']+", pane.get("title", "")):
            if url not in links:
                links.append(url)
    return links[:MAX_ITEMS]


def local_directory(context, facts):
    target = context.get("target", {})
    if not context.get("observed") or target.get("transport") != "uds":
        raise Stopped("refused", "filesystem picker needs an observed local UDS target; paths.read adapter pending")
    if target.get("satellite"):
        raise Stopped("refused", "remote filesystem must use captured-host paths.read, never local cwd")
    captured = facts.get("captured") or {}
    cwd = captured.get("cwd")
    if not cwd or not os.path.isabs(cwd):
        raise Stopped("refused", "captured pane has no absolute working directory")
    return cwd


def directory_entries(mode, cwd):
    entries = []
    with os.scandir(cwd) as scan:
        for index, entry in enumerate(scan):
            if index == 1024 or len(entries) == MAX_ITEMS:
                break
            matches = entry.is_file(follow_symlinks=False)
            if mode == "project":
                matches = entry.is_dir(follow_symlinks=False)
            if matches:
                entries.append(entry.path)
    return sorted(entries)


def picker_rows(choices):
    rows = []
    size = 0
    for text in choices:
        row = {"id": str(len(rows)), "label": text, "detail": ""}
        size += len(json.dumps(row).encode())
        if size > 48000:
            break
        rows.append(row)
    return rows


def run(dialogue, mode):
    facts = dialogue.request("panes.read", {"effect": "read_panes"}, "panes")
    if mode == "link":
        choices = session_links(facts)
    else:
        choices = directory_entries(mode, local_directory(dialogue.context, facts))
    rows = picker_rows(choices)
    if not rows:
        dialogue.complete("No matching items in captured session")
        return
    preferences(dialogue.state, counter="opened")
    result = dialogue.request("client.pick", {"effect": "pick", "title": "Pick " + mode,
                                             "items": rows}, "pick")
    selected = result["id"]
    if selected not in {row["id"] for row in rows}:
        raise ValueError("invalid picker selection")
    dialogue.request("panes.paste", {"effect": "paste", "text": shlex.quote(choices[int(selected)])}, "pasted")
    preferences(dialogue.state, counter="pasted")
    dialogue.complete("Selection pasted")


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
