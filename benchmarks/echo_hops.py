"""How long a key takes through a real phux server, one hop at a time.

    python3 benchmarks/echo_hops.py run /path/to/phux
    python3 benchmarks/echo_hops.py gate /path/to/phux-before /path/to/phux-after
    python3 benchmarks/echo_hops.py gate /path/to/phux /path/to/phux --slow-after

`run` prints one build's times as JSON. `gate` measures the first build
twice as often as the second, in turn, to learn how much the same program
differs from itself, and fails when the second is slower than that.
`--slow-after` runs the second with PHUX_ECHO_FAST=0, which must fail: that
is how to tell the gate can see a slowdown at all.

Keys are typed one at a time into a raw `cat`, through a real attached
client, and timed with PHUX_ECHO_HOPS. Two paths, never averaged:

  letter         plain text, which the server writes where it read it
  enter, ctrl    queued: input lane, pane actor, pane writer
  kitty-letter   the same letter when the program turned on the Kitty
                 keyboard protocol: queued

Measures, in microseconds:

  key_to_write     the server read the key -> the PTY has it
  output_to_client the PTY's output was read -> it is on the client's socket
                   (idle only: the trace does not name the pane, and in
                   `flood` another pane is printing as fast as it can)
  write_to_client  the PTY has the key -> its echo is on the client's socket,
                   the program's own time included

Use release builds and a quiet machine. Python 3.11+, no dependencies. The
server gets its own socket, home and state, all under one temporary folder.
"""

import argparse
import contextlib
import fcntl
import json
import os
import pty
import select
import shutil
import struct
import subprocess
import sys
import tempfile
import termios
import time
from typing import NamedTuple

# Keys by scenario: what is typed, and what the program prints first.
SCENARIOS = {
    "letter": (b"a", ""),
    "enter": (b"\r", ""),
    "ctrl": (b"\x17", ""),
    "kitty-letter": (b"a", "\\033[>1u"),
}
LOADS = ("idle", "flood")
PERCENTILES = (50, 99)
WAIT = 10.0


class Hop(NamedTuple):
    pid: int
    name: str
    at: int
    thread: str


def parse(text):
    """The whole lines of a trace."""
    hops = []
    for line in text.splitlines():
        pid, name, at, thread = line.split("\t")
        hops.append(Hop(int(pid), name, int(at), thread))
    return hops


def first(hops, name, after=0):
    return next((hop for hop in hops if hop.name == name and hop.at >= after), None)


def key(hops, server, load):
    """One key's measures and the threads it crossed, or None if not done."""
    hops = sorted((hop for hop in hops if hop.pid == server), key=lambda hop: hop.at)
    received = first(hops, "server_recv")
    written = received and first(hops, "pty_write", received.at)
    if not written:
        return None
    measures = {"key_to_write": written.at - received.at}
    if load == "idle":
        # The echo can be read before the writer has noted its own write.
        read = first(hops, "pty_read", received.at)
        parsed = read and first(hops, "main", read.at)
        sent = parsed and first(hops, "frame_send", parsed.at)
        if sent:
            measures["output_to_client"] = sent.at - read.at
    else:
        sent = first(hops, "frame_send", written.at)
    if not sent:
        return None
    measures["write_to_client"] = max(0, sent.at - written.at)
    path = [received.thread]
    for name in ("lane", "actor", "pty_write"):
        hop = first(hops, name, received.at)
        if hop and hop.at <= written.at and hop.thread != path[-1]:
            path.append(hop.thread)
    return measures, path


def percentile(values, wanted):
    """Nearest rank, so a reported time is one that happened."""
    ranked = sorted(values)
    return ranked[max(0, -(-wanted * len(ranked) // 100) - 1)]


def summarize(samples):
    """Every key must have crossed the same threads: that count is exact."""
    paths = {tuple(path) for _, path in samples}
    if len(paths) != 1:
        raise RuntimeError(f"keys of one kind took different paths: {sorted(paths)}")
    names = samples[0][0]
    return {
        "keys": len(samples),
        "threads": list(paths.pop()),
        "micros": {
            name: {
                f"p{wanted}": percentile([taken[name] for taken, _ in samples], wanted) / 1000
                for wanted in PERCENTILES
            }
            for name in names
        },
    }


def verdict(before, after):
    """Compare several summaries of one scenario with several of another.

    `before` ran more than once, so its spread is the noise. `after` passes
    when its best run is no slower than the slowest `before` by more than
    that spread, and crosses no more threads.
    """
    failures = []
    if len(after[0]["threads"]) > len(before[0]["threads"]):
        failures.append(f"threads: {before[0]['threads']} -> {after[0]['threads']}")
    lines = []
    for name, points in before[0]["micros"].items():
        for point in points:
            was = [summary["micros"][name][point] for summary in before]
            now = min(summary["micros"][name][point] for summary in after)
            limit = max(was) + (max(was) - min(was))
            line = f"{name} {point}: {min(was):.1f}..{max(was):.1f} -> {now:.1f} us (limit {limit:.1f})"
            lines.append(line)
            if now > limit:
                failures.append(line)
    return lines, failures


class Server:
    """A private server and one client attached to a raw `cat`."""

    def __init__(self, binary, root, scenario, load, fast):
        self.binary = os.path.abspath(shutil.which(binary) or binary)
        self.root = root
        self.trace_path = os.path.join(root, "hops")
        self.socket = os.path.join(root, "s")
        env = {
            "HOME": root,
            "PATH": "/usr/bin:/bin",
            "SHELL": "/bin/sh",
            "TERM": "xterm-256color",
            "LANG": "en_US.UTF-8",
            "PHUX_NO_UPDATE_CHECK": "1",
            "PHUX_NO_AUTO_LISTEN": "1",
            "PHUX_ECHO_HOPS": self.trace_path,
        }
        for name in ("CONFIG", "STATE", "DATA"):
            env[f"XDG_{name}_HOME"] = os.path.join(root, name.lower())
        env["XDG_RUNTIME_DIR"] = os.path.join(root, "run")
        os.mkdir(env["XDG_RUNTIME_DIR"], 0o700)
        if not fast:
            env["PHUX_ECHO_FAST"] = "0"
        self.env = env
        self.keys, prints = SCENARIOS[scenario]
        self.load = load
        self.process = subprocess.Popen(
            [self.binary, "server", "--socket", self.socket, "--session", "first"],
            env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        self.client = None
        try:
            self.start(prints)
        except BaseException:
            self.stop()
            raise

    def start(self, prints):
        until(lambda: self.run("ls", check=False).returncode == 0, "the server to answer")
        if self.load == "flood":
            self.run("new", "--json", "-s", "flood", "--", "/bin/sh", "-c",
                     "while :; do printf '%080d\\n' 0; done")
        cat = f"stty raw -echo; printf '{prints}ready'; exec cat"
        self.run("new", "--json", "-s", "typing", "--", "/bin/sh", "-c", cat)
        pid, self.client = pty.fork()
        if pid == 0:
            os.execve(self.binary, [self.binary, "--socket", self.socket, "attach", "typing"], self.env)
        self.client_pid = pid
        fcntl.ioctl(self.client, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 120, 0, 0))
        self.trace = open(self.trace_path, encoding="utf-8")
        self.partial = ""
        seen = b""
        deadline = time.monotonic() + WAIT
        while b"ready" not in seen:
            if time.monotonic() > deadline:
                raise TimeoutError(f"the client never showed the pane: {seen[-200:]!r}")
            seen += self.drain(0.05)
        time.sleep(1)  # the attach's own frames
        self.drain(0)

    def run(self, *args, check=True):
        return subprocess.run([self.binary, "--socket", self.socket, *args], env=self.env,
                              check=check, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                              stderr=subprocess.DEVNULL, timeout=WAIT)

    def drain(self, wait):
        """Read what the client drew, answering what it asks a terminal."""
        drawn = b""
        while select.select([self.client], [], [], wait)[0]:
            chunk = os.read(self.client, 65536)
            if b"\x1b[c" in chunk:
                os.write(self.client, b"\x1b[?1;2c")
            drawn += chunk
            wait = 0
        return drawn

    def new_hops(self):
        text = self.partial + self.trace.read()
        whole, _, self.partial = text.rpartition("\n")
        return parse(whole)

    def press(self):
        """Type one key and wait for its echo to reach the client."""
        self.new_hops()
        os.write(self.client, self.keys)
        hops = []
        deadline = time.monotonic() + WAIT
        while time.monotonic() < deadline:
            self.drain(0.0005)
            hops += self.new_hops()
            done = key(hops, self.process.pid, self.load)
            if done:
                return done
        raise TimeoutError(f"no echo; saw {[hop.name for hop in hops][-20:]}")

    def stop(self):
        if self.client is not None:
            with contextlib.suppress(ProcessLookupError):
                os.kill(self.client_pid, 15)
            os.close(self.client)
            os.waitpid(self.client_pid, 0)
        self.process.terminate()
        try:
            self.process.wait(WAIT)
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.process.wait()


def until(ready, what):
    deadline = time.monotonic() + WAIT
    while not ready():
        if time.monotonic() > deadline:
            raise TimeoutError(f"waited {WAIT}s for {what}")
        time.sleep(0.05)


def measure(binary, scenario, load, options, fast=True):
    with tempfile.TemporaryDirectory(prefix="px-hops-", dir="/tmp") as root:
        server = Server(binary, root, scenario, load, fast)
        try:
            for _ in range(options.warmup):
                server.press()
            samples = []
            for _ in range(options.keys):
                samples.append(server.press())
                time.sleep(options.gap / 1000)
            return summarize(samples)
        finally:
            server.stop()


def run(options):
    result = {
        f"{scenario}/{load}": measure(options.binary, scenario, load, options, not options.slow)
        for load in options.loads
        for scenario in options.scenarios
    }
    print(json.dumps(result, indent=2))
    return 0


def gate(options):
    failed = False
    for load in options.loads:
        for scenario in options.scenarios:
            before, after = [], []
            for _ in range(options.rounds):
                before.append(measure(options.before, scenario, load, options))
                after.append(measure(options.after, scenario, load, options, not options.slow_after))
                before.append(measure(options.before, scenario, load, options))
            lines, failures = verdict(before, after)
            failed |= bool(failures)
            print(f"{'FAIL' if failures else 'ok'} {scenario}/{load}: {options.keys} keys, "
                  f"threads {' > '.join(after[0]['threads'])}")
            for line in failures + [line for line in lines if line not in failures]:
                print(f"  {'FAIL ' if line in failures else ''}{line}")
            sys.stdout.flush()
    return int(failed)


def selftest():
    """The arithmetic, over a made-up trace: no server and no clock."""
    def trace(*rows):
        return parse("".join(f"{pid}\t{name}\t{at}\t{thread}\n" for pid, name, at, thread in rows))

    queued = trace(
        (9, "server_recv", 1, "main"),  # another process's
        (1, "server_recv", 1000, "main"),
        (1, "lane", 2000, "lane"),
        (1, "actor", 3000, "main"),
        (1, "pty_write", 5000, "writer"),
        (1, "pty_read", 7000, "reader"),
        (1, "main", 8000, "main"),
        (1, "frame_send", 11000, "main"),
    )
    measures, path = key(queued, 1, "idle")
    assert measures == {"key_to_write": 4000, "output_to_client": 4000, "write_to_client": 6000}
    assert path == ["main", "lane", "main", "writer"], path
    assert "output_to_client" not in key(queued, 1, "flood")[0]
    assert key(queued[:-1], 1, "idle") is None and key(queued[:3], 1, "flood") is None
    inline = trace(
        (1, "server_recv", 1000, "main"),
        (1, "pty_read", 1400, "reader"),  # the echo beat the note of the write
        (1, "pty_write", 1500, "main"),
        (1, "main", 1600, "main"),
        (1, "frame_send", 1700, "main"),
    )
    fast = key(inline, 1, "idle")
    assert fast == ({"key_to_write": 500, "output_to_client": 300, "write_to_client": 200}, ["main"])

    assert [percentile(range(1, 201), wanted) for wanted in (50, 99, 100)] == [100, 198, 200]
    try:
        summarize([fast, (measures, path)])
    except RuntimeError:
        pass
    else:
        raise AssertionError("two paths were averaged")

    def took(micros, threads=("main",)):
        return {"threads": list(threads), "micros": {"key_to_write": {"p50": micros}}}

    noisy = [took(10), took(12)]
    assert verdict(noisy, [took(14)])[1] == [], "inside the noise"
    assert len(verdict(noisy, [took(14.1)])[1]) == 1, "outside it"
    assert verdict(noisy, [took(40), took(11)])[1] == [], "one bad run is not a slowdown"
    assert len(verdict(noisy, [took(10, ("main", "lane"))])[1]) == 1, "one more thread"
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    verbs = parser.add_subparsers(dest="verb", required=True)
    verbs.add_parser("selftest", help="check the arithmetic; starts nothing")
    one = verbs.add_parser("run", help="measure one build")
    one.add_argument("binary")
    one.add_argument("--slow", action="store_true", help="with PHUX_ECHO_FAST=0")
    two = verbs.add_parser("gate", help="fail when AFTER is slower than BEFORE's own noise")
    two.add_argument("before")
    two.add_argument("after")
    two.add_argument("--slow-after", action="store_true", help="AFTER with PHUX_ECHO_FAST=0")
    two.add_argument("--rounds", type=int, default=3,
                     help="more rounds learn the noise better; one is not enough")
    for verb in (one, two):
        verb.add_argument("--keys", type=int, default=2000)
        verb.add_argument("--warmup", type=int, default=50)
        verb.add_argument("--gap", type=float, default=2, help="milliseconds between keys")
        verb.add_argument("--scenarios", nargs="+", choices=SCENARIOS, default=list(SCENARIOS))
        verb.add_argument("--loads", nargs="+", choices=LOADS, default=list(LOADS))
    options = parser.parse_args()
    if options.verb == "selftest":
        return selftest()
    return run(options) if options.verb == "run" else gate(options)


if __name__ == "__main__":
    sys.exit(main())
