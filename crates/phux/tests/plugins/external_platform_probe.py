#!/usr/bin/env python3
"""Qualification-only external child, copied into a test package by the driver.

No sockets or private client tokens: every mutation uses the captured dialogue.
A receipt records actual typed replies, not presumed keystroke delivery.
"""
import os
import shlex
import sys
from protocol import Dialogue, Stopped
from state import locked, publish
from presentation import write_snapshot


def save(dialogue, receipt):
    with locked(dialogue.state):
        publish(dialogue.state, "qualification.json", receipt)


def step(dialogue, receipt, capability, effect, kind):
    value = dialogue.request(capability, effect, kind)
    receipt["effects"].append({"effect": effect, "value": value})
    save(dialogue, receipt)
    return value


def paste_once(dialogue, receipt, text):
    """Only this raw-sink probe can continue independent UI after unknown delivery."""
    effect = {"effect": "paste", "text": shlex.quote(text)}
    failure = None
    try:
        value = dialogue.request("panes.paste", effect, "pasted")
        result = {"status": "success", "value": value}
    except Stopped as error:
        result = error.result  # Genuine host outcome, never a synthesized success.
        value = None
        failure = error
    receipt["paste_result"] = result
    receipt["effects"].append({"effect": effect, "value": value, "result": result})
    save(dialogue, receipt)
    if failure is not None and failure.status != "unknown_delivery":
        raise failure
    return result


def run(dialogue, receipt):
    facts = step(dialogue, receipt, "panes.read", {"effect": "read_panes"}, "panes")
    write_snapshot(dialogue.invocation, dialogue.context, facts)
    captured = facts.get("captured")
    if not captured:
        raise ValueError("qualification needs a captured pane snapshot")
    receipt["captured"] = captured["pane"]
    others = [pane for pane in facts["panes"] if pane["pane"] != captured["pane"]]
    if not others:
        raise ValueError("qualification requires another visible pane")
    text = step(dialogue, receipt, "client.input", {"effect": "input", "title": "Qualification input",
                                                  "initial": ""}, "input")["text"]
    chosen = step(dialogue, receipt, "client.pick", {"effect": "pick", "title": "Qualification focus",
                  "items": [{"id": "other", "label": "FOCUS-OTHER", "detail": others[0]["title"]}]}, "pick")
    if chosen["id"] != "other":
        raise ValueError("invalid qualification pick")
    other = others[0]["pane"]
    receipt["selected"] = other
    step(dialogue, receipt, "panes.focus", {"effect": "focus_pane", "pane": other}, "focused")
    step(dialogue, receipt, "panes.read", {"effect": "read_screen"}, "screen")
    step(dialogue, receipt, "paths.read", {"effect": "list_paths", "query": "picked"}, "paths")
    step(dialogue, receipt, "panes.resize", {"effect": "resize_pane", "direction": "right", "amount": 1}, "resized")
    opened = step(dialogue, receipt, "panes.open", {"effect": "open_pane", "pane": "context",
                  "placement": "overlay"}, "opened")
    pasted = paste_once(dialogue, receipt, text)
    notice = ("Qualification paste acknowledged" if pasted["status"] == "success" else
              "Raw paste sent once; host delivery unknown. Sink observation is independent, not an ACK.")
    step(dialogue, receipt, "client.notify", {"effect": "notify", "message": notice, "error": False}, "notified")
    step(dialogue, receipt, "client.pick", {"effect": "pick", "title": "Close owned qualification pane",
                  "items": [{"id": "close", "label": "Close owned qualification pane"}]}, "pick")
    step(dialogue, receipt, "panes.close", {"effect": "close_pane", "handle": opened["handle"]}, "closed")
    receipt["completed"] = True
    save(dialogue, receipt)
    dialogue.complete("Qualification finished; host paste status: " + pasted["status"])


def main():
    dialogue = Dialogue()
    receipt = {"pid": os.getpid(), "invocation_path": str(dialogue.invocation),
               "context": dialogue.context, "effects": [], "completed": False}
    try:
        run(dialogue, receipt)
    except (ValueError, KeyError, TypeError, OSError, Stopped) as error:
        receipt["error"] = str(error)
        save(dialogue, receipt)
        raise


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, TypeError, OSError, Stopped) as error:
        print(str(error), file=sys.stderr)
        sys.exit(1)
