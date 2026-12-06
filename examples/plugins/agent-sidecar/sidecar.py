#!/usr/bin/env python3
"""Contextual navigation using only captured stdio effects; no server connection."""
import json
import sys
from protocol import Dialogue, Stopped
from state import preferences
from presentation import clean, write_snapshot


def capture(dialogue):
    facts = dialogue.request("panes.read", {"effect": "read_panes"}, "panes")
    if len(facts["panes"]) > 256:
        raise ValueError("too many pane facts")
    write_snapshot(dialogue.invocation, dialogue.context, facts)
    return facts


def pane_items(facts, filter_text):
    items = []
    size = 0
    for pane in facts["panes"][:64]:
        label = clean(pane["title"])
        detail = " · ".join(clean(pane.get(key), 64) for key in ("agent", "state", "cwd"))
        if filter_text.casefold() not in (label + detail).casefold():
            continue
        item = {"id": "pane-" + str(len(items)), "label": label, "detail": detail, "pane": pane["pane"]}
        size += len(json.dumps(item).encode())
        if size > 48000:
            break
        items.append(item)
    return items


def select(dialogue, facts, filter_text):
    panes = pane_items(facts, filter_text)
    commands = [{"id": "refresh", "label": "Refresh captured session"},
                {"id": "filter", "label": "Set persistent agent filter"},
                {"id": "done", "label": "Close context"}]
    rows = [{key: item[key] for key in ("id", "label", "detail")} for item in panes]
    value = dialogue.request("client.pick", {"effect": "pick", "title": "Session agent context",
                             "items": rows + commands}, "pick")
    selected = value["id"]
    known = {item["id"] for item in rows + commands}
    if selected not in known:
        raise ValueError("host selected an unknown item")
    return selected, {item["id"]: item["pane"] for item in panes}


def interact(dialogue, facts):
    settings = preferences(dialogue.state, counter="opened")
    # Bounded by the host deadline and an example-specific iteration budget.
    for _ in range(20):
        selected, panes = select(dialogue, facts, settings["filter"])
        if selected == "done":
            return "Context closed", None
        if selected == "refresh":
            facts = capture(dialogue)
            preferences(dialogue.state, counter="refreshed")
            continue
        if selected == "filter":
            value = dialogue.request("client.input", {"effect": "input", "title": "Agent filter",
                                     "initial": settings["filter"]}, "input")
            settings = preferences(dialogue.state, filter_text=value["text"])
            continue
        return "Selected pane focused locally", panes[selected]
    return "Context iteration limit reached", None


def run(dialogue):
    facts = capture(dialogue)
    opened = dialogue.request("panes.open", {"effect": "open_pane", "pane": "context",
                              "placement": "overlay"}, "opened")
    handle = opened["handle"]
    if not isinstance(handle, str) or not handle:
        raise ValueError("host returned an invalid owned handle")
    try:
        message, focus = interact(dialogue, facts)
    except Stopped as error:
        # Stale/disconnected/protocol/unknown outcomes retire through the host.
        # Only explicit user cancellation keeps a dialogue usable for owned close.
        if error.status != "cancelled":
            raise
        message, focus = "Context cancelled", None
    # Dismiss our own modal before moving local keyboard focus behind it.
    dialogue.request("panes.close", {"effect": "close_pane", "handle": handle}, "closed")
    preferences(dialogue.state, counter="closed")
    if focus is not None:
        dialogue.request("panes.focus", {"effect": "focus_pane", "pane": focus}, "focused")
        preferences(dialogue.state, counter="focused")
    dialogue.complete(message)


def main():
    dialogue = Dialogue()
    try:
        run(dialogue)
    except Stopped as error:
        if error.status == "cancelled":
            dialogue.complete("Context cancelled")
            return
        raise


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, TypeError, OSError, Stopped) as error:
        print(str(error), file=sys.stderr)
        sys.exit(1)
