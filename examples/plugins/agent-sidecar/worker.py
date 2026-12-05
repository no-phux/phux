#!/usr/bin/env python3
"""Supervised worker proving durable startup lifecycle without using owner RPC."""
import os
from pathlib import Path
import signal
import threading
import time
from state import locked, preferences, publish


def main():
    root = Path(os.environ["PHUX_PLUGIN_STATE"])
    stopped = threading.Event()
    signal.signal(signal.SIGTERM, lambda *_: stopped.set())
    signal.signal(signal.SIGINT, lambda *_: stopped.set())
    preferences(root, counter="worker_starts")
    while not stopped.is_set():
        with locked(root):
            publish(root, "worker.json", {"pid": os.getpid(), "observed_at": time.time(),
                                         "status": "running"})
        stopped.wait(2)
    with locked(root):
        publish(root, "worker.json", {"pid": os.getpid(), "observed_at": time.time(),
                                     "status": "stopped"})


if __name__ == "__main__":
    main()
