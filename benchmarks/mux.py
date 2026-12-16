"""python3 benchmarks/mux.py /path/to/phux tmux

Python 3.11+. Single lifecycle samples, 11-run medians for echo and queries,
in milliseconds to observable output, not GPU presentation. Use a private
server and home per run. cached-create repeats cold-create with a new home
and socket but the same private runtime directory (including phux's cached
pane launcher). Both creates must reach READY on attach after timing.
RSS includes the server's allocator and caches.
"""

import json
import os
import pty
import select
import shutil
import subprocess
import sys
import tempfile
import termios
from statistics import median
from time import monotonic


def until(fd, marker):
    deadline = monotonic() + 20
    data = b""
    while marker not in data:
        if not select.select([fd], [], [], max(0, deadline - monotonic()))[0]:
            raise TimeoutError((marker, data[-200:]))
        chunk = os.read(fd, 65536)
        if not chunk:
            raise EOFError(marker)
        data = data[-len(marker):] + chunk
        if b"\x1b[c" in data:
            os.write(fd, b"\x1b[?1;2c")
            data = data.replace(b"\x1b[c", b"")


def queries(tmux, run, measure):
    snapshot = ["capture-pane", "-p"] if tmux else ["snapshot", "test"]
    if b"FINISHED" not in run(*snapshot):
        raise RuntimeError("missing output")
    measure("snapshot", lambda: run(*snapshot))
    history = (["capture-pane", "-p", "-S", "-1000"] if tmux else
               ["snapshot", "--scrollback=1000", "--unwrap", "test"])
    if run(*history).count(b"building ") < 1000:
        raise RuntimeError("missing history")
    measure("history-1k", lambda: run(*history))
    for panes in (1, 16):
        for _ in range(panes - 1):
            run(*(["new-window", "-d"] if tmux else ["spawn", "--session", "test", "--"]),
                "/bin/cat")
        listing = ["list-panes", "-a", "-F", "#{pane_id}"] if tmux else ["ls", "-q", "test"]
        if len(run(*listing).splitlines()) != panes:
            raise RuntimeError("incorrect pane count")
        measure(f"ls-{panes}", lambda: run(*listing))


def bench(binary, home, cached_runtime=None):
    tmux = os.path.basename(binary) == "tmux"
    env = dict(
        HOME=home, PATH="/usr/bin:/bin", SHELL="/bin/sh",
        TERM="xterm-256color", LANG="en_US.UTF-8", XDG_RUNTIME_DIR=cached_runtime or home,
    )
    cmd = [os.path.abspath(shutil.which(binary)), "-S" if tmux else "--socket", home + "/s"]

    def run(*args):
        return subprocess.check_output([*cmd, *args], cwd=home, env=env, timeout=20)

    def measure(label, action, count=11):
        samples = []
        for _ in range(count):
            start = monotonic()
            action()
            samples.append((monotonic() - start) * 1000)
        print(binary, label, round(median(samples), 3), flush=True)

    with open(home + "/log", "wb") as log:
        # Fit both the full tmux window and phux's narrower default pane.
        log.write((b"building " + b"x" * 40 + b"\n") * 42000)
    script = "stty -echo; echo READY; read x; cat log && echo FINISHED; exec cat"
    if tmux:
        new = ["new-session", "-d", "-s", "test"]
        attach = ["attach", "-t", "test"]
        detach = ["detach-client", "-s", "test"]
        stop = ["kill-server"]
    else:
        new = ["new", "--json", "-s", "test", "--"]
        attach = ["attach", "test"]
        detach = ["detach", "--yes", "test"]
        stop = ["kill", "--server"]
    try:
        label = "cached-create" if cached_runtime else "cold-create"
        measure(label, lambda: run(*new, "/bin/sh", "-c", script), 1)

        def connect(marker):
            nonlocal client, master, slave
            master, slave = pty.openpty()
            termios.tcsetwinsize(slave, (24, 80))
            client = subprocess.Popen(
                [*cmd, *attach], cwd=home, env=env,
                pass_fds=(slave,), preexec_fn=lambda: os.login_tty(slave),
            )
            until(master, marker)

        def disconnect():
            nonlocal master
            if master is None:
                return
            os.close(slave)
            os.close(master)
            master = None
            if client:
                client.wait(timeout=5)

        client = master = slave = None
        try:
            if cached_runtime:
                connect(b"READY")
                run(*detach)
                return
            measure("attach", lambda: connect(b"READY"), 1)
            if tmux:
                pid = run("display-message", "-p", "#{pid}")
            else:
                pid = json.loads(run("status", "--json"))["pid"]

            def rss():
                return int(subprocess.check_output(["ps", "-o", "rss=", "-p", str(int(pid))]))

            before = rss()
            measure("2.1MB", lambda: (os.write(master, b"go\r"), until(master, b"FINISHED")), 1)
            print(binary, "rss-delta-KiB", rss() - before)
            for_echo = iter(b"abcdefghijk")

            def echo():
                # Change every cell so a differential renderer emits the marker.
                marker = bytes([next(for_echo)]) * 5
                os.write(master, marker + b"\r")
                until(master, marker)

            measure("echo", echo)
            run(*detach)
            disconnect()
            measure("reattach", lambda: connect(b"FINISHED"), 1)
            queries(tmux, run, measure)
        finally:
            disconnect()
    finally:
        if os.path.exists(home + "/s"):
            run(*stop)


for name in sys.argv[1:]:
    with tempfile.TemporaryDirectory() as root:
        bench(name, root)
        with tempfile.TemporaryDirectory() as fresh:
            bench(name, fresh, cached_runtime=root)
