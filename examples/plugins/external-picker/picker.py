#!/usr/bin/env python3
"""A deliberately small stdio-v1 client; stdout is reserved for protocol frames."""
import json
import os
import re
import shlex
import sys

MAX_LINE = 65536
MAX_ITEMS = 256


def receive():
    line = sys.stdin.buffer.readline(MAX_LINE + 2)
    if not line.endswith(b"\n") or len(line) > MAX_LINE + 1:
        raise ValueError("missing or oversized host frame")
    value = json.loads(line)
    if not isinstance(value, dict):
        raise ValueError("host frame is not an object")
    return value


def send(value):
    encoded = json.dumps(value, ensure_ascii=True, separators=(",", ":"))
    if len(encoded.encode()) > MAX_LINE:
        raise ValueError("outgoing frame too large")
    print(encoded, flush=True)


class Dialogue:
    def __init__(self):
        hello = receive()
        if hello.get("type") != "hello" or hello.get("protocol") != "stdio-v1":
            raise ValueError("expected stdio-v1 hello")
        self.capabilities = hello["capabilities"]
        self.next_id = 1

    def request(self, capability, effect):
        if capability not in self.capabilities:
            raise ValueError("unsupported capability: " + capability)
        request_id = self.next_id
        self.next_id += 1
        send({"type": "request", "id": request_id, "effect": effect})
        reply = receive()
        if reply.get("type") != "reply" or reply.get("id") != request_id:
            raise ValueError("uncorrelated host reply")
        result = reply["result"]
        if result.get("status") != "success":
            raise ValueError(result.get("status", "invalid result") + ": " + result.get("reason", ""))
        return result["value"]


def candidates(mode, facts):
    if mode == "link":
        titles = (pane.get("title", "") for pane in facts.get("panes", []))
        return list(dict.fromkeys(url for title in titles for url in re.findall(r"https?://[^\s<>\"']+", title)))[:MAX_ITEMS]
    captured = facts.get("captured") or {}
    cwd = captured.get("cwd")
    if not cwd or not os.path.isabs(cwd):
        raise ValueError("captured pane has no absolute working directory")
    # A bounded, shallow directory listing: no traversal and no ambient cwd fallback.
    entries = []
    with os.scandir(cwd) as scan:
        for index, entry in enumerate(scan):
            if index == 1024 or len(entries) == MAX_ITEMS:
                break
            if (mode == "project" and entry.is_dir(follow_symlinks=False)) or (mode == "file" and entry.is_file(follow_symlinks=False)):
                entries.append(entry.path)
    return sorted(entries)


def main():
    if len(sys.argv) != 2 or sys.argv[1] not in ("file", "project", "link"):
        raise ValueError("expected file, project or link")
    mode = sys.argv[1]
    dialogue = Dialogue()
    facts = dialogue.request("panes.read", {"effect": "read_panes"})
    if facts.get("kind") != "panes":
        raise ValueError("invalid pane facts")
    choices = candidates(mode, facts)
    if not choices:
        send({"type": "complete", "message": "No matching items in captured session"})
        return
    items = [{"id": str(i), "label": text, "detail": ""} for i, text in enumerate(choices)]
    result = dialogue.request("client.pick", {"effect": "pick", "title": "Pick " + mode, "items": items})
    selected = result.get("id")
    if result.get("kind") != "pick" or selected not in {item["id"] for item in items}:
        raise ValueError("invalid picker selection")
    value = dialogue.request("panes.paste", {"effect": "paste", "text": shlex.quote(choices[int(selected)])})
    if value.get("kind") != "pasted":
        raise ValueError("invalid paste acknowledgement")
    send({"type": "complete", "message": "Selection pasted"})


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, TypeError, OSError, json.JSONDecodeError) as error:
        print(str(error), file=sys.stderr)
        sys.exit(1)
