#!/usr/bin/env python3
"""Qualification-only untrusted multiline paste; a success is a test failure."""
import os
import sys
from protocol import Dialogue, Stopped
from state import locked, publish

TEXT = "MULTILINE_MUST_NOT_ARRIVE\nSECOND_LINE_MUST_NOT_ARRIVE\n"


def save(dialogue, receipt):
    with locked(dialogue.state):
        publish(dialogue.state, "negative.json", receipt)


def main():
    dialogue = Dialogue()
    dialogue.request("panes.read", {"effect": "read_panes"}, "panes")
    receipt = {"pid": os.getpid(), "requested": True, "status": "pending", "text": TEXT}
    save(dialogue, receipt)
    try:
        dialogue.request("panes.paste", {"effect": "paste", "text": TEXT}, "pasted")
    except Stopped as error:
        receipt["status"] = error.status
        receipt["reason"] = str(error)
        save(dialogue, receipt)
        if error.status not in ("refused", "cancelled", "unsupported"):
            raise  # Unknown delivery is not an acknowledged non-delivery or retry.
        dialogue.complete("Multiline input was not admitted")
        return
    receipt["status"] = "unexpected_success"
    save(dialogue, receipt)
    raise ValueError("untrusted multiline paste was unexpectedly acknowledged")


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, TypeError, OSError, Stopped) as error:
        print(str(error), file=sys.stderr)
        sys.exit(1)
