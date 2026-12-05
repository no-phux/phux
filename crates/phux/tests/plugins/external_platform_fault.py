#!/usr/bin/env python3
"""Qualification-only faulty child. No external process or server access."""
import sys
import time

sys.stdin.buffer.readline(65538)  # Await the runtime hello, not an ambient socket.
mode = sys.argv[1]
if mode == "malformed":
    print("{not-json", flush=True)
elif mode == "oversized":
    print("x" * 65537, flush=True)
elif mode == "duplicate":
    print('{"type":"request","id":1,"effect":{"effect":"read_panes"}}', flush=True)
    sys.stdin.buffer.readline(65538)
    print('{"type":"request","id":1,"effect":{"effect":"read_panes"}}', flush=True)
elif mode == "death":
    sys.exit(7)
elif mode == "wait":
    time.sleep(60)
else:
    sys.exit(2)
