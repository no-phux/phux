"""Owned native Rune processes and window-only evidence (no OS input/AX bridge)."""
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import struct
import subprocess
import time
import zlib

from external_platform_support import accepting, stop, until


@contextmanager
def server(private):
    """Same foreground Private.server path, with explicit child provenance retained."""
    command = [*private.cli, "server", "--session", "bootstrap", "--exit-after-idle", "120"]
    with (private.output / "server.log").open("wb") as log:
        child = subprocess.Popen(command, env=private.env, cwd=private.root,
                                 stdin=subprocess.DEVNULL, stdout=log, stderr=log)
        try:
            (private.output / "native-server-process.json").write_text(json.dumps({
                "pid": child.pid, "argv": command, "binary_sha256": digest(private.phux),
                "private_socket": str(private.route), "environment": private.env,
            }, indent=2))
            until(lambda: accepting(private.route), bool, "native private server socket")
            yield
        finally:
            stop(child)
            private.save_state()


def read_json(path):
    return json.loads(Path(path).read_text())


def png_data(path):
    data = Path(path).read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", path
    offset, compressed, dimensions = 8, bytearray(), None
    while offset < len(data):
        length = struct.unpack_from(">I", data, offset)[0]
        kind = data[offset + 4:offset + 8]
        payload = data[offset + 8:offset + 8 + length]
        if kind == b"IHDR":
            width, height, depth, color, *_ = struct.unpack(">IIBBBBB", payload)
            assert depth == 8 and color == 6, (depth, color)
            assert 0 < width * height <= 16_777_216, (width, height)
            dimensions = width, height
        if kind == b"IDAT":
            compressed.extend(payload)
        offset += length + 12
    assert dimensions, "PNG has no dimensions"
    width, height = dimensions
    raw = zlib.decompress(compressed)
    stride = width * 4
    assert len(raw) == (stride + 1) * height
    return dimensions, stride, raw


def png_pixels(path):
    """Find rendered variation anywhere in the bounded, fully decompressed frame."""
    dimensions, stride, raw = png_data(path)
    prior, colors = bytearray(stride), set()
    for row in range(dimensions[1]):
        start = row * (stride + 1)
        current = decode_row(raw[start], raw[start + 1:start + 1 + stride], prior)
        colors.update(bytes(current[i:i + 4]) for i in range(0, stride, 64))
        if len(colors) > 8:
            return dimensions
        prior = current
    assert len(colors) > 8, "native PNG sample has no meaningful rendered variation"
    return dimensions


def decode_row(filtering, data, prior):
    current = bytearray(data)
    for index, value in enumerate(current):
        left = current[index - 4] if index >= 4 else 0
        corner = prior[index - 4] if index >= 4 else 0
        current[index] = (value + predictor(filtering, left, prior[index], corner)) & 255
    return current


def predictor(filtering, left, up, corner):
    if filtering == 0:
        return 0
    if filtering == 1:
        return left
    if filtering == 2:
        return up
    if filtering == 3:
        return (left + up) // 2
    assert filtering == 4, filtering
    estimate = left + up - corner
    distances = [abs(estimate - value) for value in (left, up, corner)]
    return (left, up, corner)[distances.index(min(distances))]


class Native:
    def __init__(self, private, binary, name, events, captures, duration, resizes=(), position=(320, 160)):
        self.private, self.name = private, name
        self.directory = private.output / name
        self.duration = duration
        self.snapshots = [item[0] for item in captures]
        script = private.output / (name + "-script.json")
        script.write_text(json.dumps(events, indent=2))
        plan = private.output / (name + "-plan.json")
        plan.write_text(json.dumps({
            "output": str(self.directory), "quit_after_ms": round(duration * 1000),
            "position": position,
            "captures": [{"name": key, "at_ms": round(at * 1000)} for key, at in captures],
            "resizes": [{"at_ms": round(at * 1000), "size": size} for at, size in resizes],
        }, indent=2))
        prefs = private.root / (name + "-prefs")
        prefs.mkdir(mode=0o700)
        environment = {**private.env, "PHUX_BIN": str(private.phux),
                       "RUNE_OPEN_INACTIVE": "1", "RUNE_PREFS_DIR": str(prefs),
                       "PHUX_RUNE_QUALIFICATION": str(plan)}
        command = [str(binary), "--socket", str(private.route), "--session", "work",
                   "--window", "main", "--window-script", str(script), "--size", "1100x720"]
        self.log_path = private.output / (name + ".log")
        self.log = self.log_path.open("wb")
        try:
            self.child = subprocess.Popen(command, env=environment, cwd=private.root,
                                          stdin=subprocess.DEVNULL, stdout=self.log, stderr=self.log)
        except BaseException:
            self.log.close()
            raise
        try:
            # __enter__ has not run: every failure after spawn must reap this exact child.
            self.started = time.monotonic()
            self.finished = False
            provenance = {"pid": self.child.pid, "argv": command, "environment": environment,
                          "binary_sha256": digest(binary), "script_sha256": digest(script),
                          "native_input": "in-process Rune dispatch on ordinary native event loop",
                          "os_input_clipboard_ax_transport_tested": False,
                          "runtime_focus_scripted_not_os_activation": any("focus" in event for event in events)}
            (private.output / (name + "-process.json")).write_text(json.dumps(provenance, indent=2))
        except BaseException:
            self.close()
            raise

    def snapshot(self, name):
        path = self.directory / (name + ".json")
        return until(lambda: read_json(path) if path.exists() else {}, bool, "native snapshot " + str(path),
                     seconds=self.duration + 20)

    def finish(self):
        timeout = max(1, self.duration + 25 - (time.monotonic() - self.started))
        code = self.child.wait(timeout=timeout)
        self.finished = True
        log = self.log_path.read_text()
        assert code == 0, (self.name, code, log[-6000:])
        assert "rune-script-window main" in log, log
        assert "rune-script-done" in log and "rune-script-error" not in log, log
        status = read_json(self.directory / "status.json")
        assert status["completed"], status
        for name in self.snapshots:
            self.verify_snapshot(name)
        presented = self.directory / "presentations.jsonl"
        assert any(json.loads(line)["presented"] for line in presented.read_text().splitlines()), \
            "no actual native presentation timestamp was observed"
        proof = {name: {suffix: digest(self.directory / (name + "." + suffix))
                        for suffix in ("json", "png", "pixels.json")} for name in self.snapshots}
        (self.directory / "evidence-sha256.json").write_text(json.dumps(proof, indent=2))

    def verify_snapshot(self, name):
        document = read_json(self.directory / (name + ".json"))
        assert document["pid"] == self.child.pid and document["ready"], document
        assert document["native_handle"], "not a native window"
        if os.uname().sysname == "Darwin":
            assert document["window_number"] > 0, "no real NSWindow number"
            focus = document["native_focus"]
            assert not focus["app_active"] and not focus["key_window"], \
                "qualification must not activate its app or take native keyboard focus"
            assert focus["visible"] and focus["unoccluded"] and not focus["minimized"], \
                "native window was not actually on screen"
        assert document["elements"] and document["accessibility"], "native frame model missing"
        pixels = read_json(self.directory / (name + ".pixels.json"))
        assert png_pixels(self.directory / (name + ".png")) == (pixels["width"], pixels["height"])

    def close(self):
        try:
            stop(self.child)
        finally:
            self.log.close()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()


def digest(path):
    with Path(path).open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def tree(document):
    return document["client"]["layout"]


def root_ratio(layout):
    return layout["split"]["ratio"]


def leaves(layout):
    if "leaf" in layout:
        return [layout["leaf"]]
    split = layout["split"]
    return leaves(split["left"]) + leaves(split["right"])


def replica_tree(document):
    groups = document["client"]["replica"]["groups"]
    assert len(groups) == 1, groups
    return groups[0]["tree"]


def near(left, right):
    return abs(left - right) < 0.002


def text(document):
    return "\n".join(str(e.get("text") or e.get("label") or "") for e in document["elements"])
