"""Private-server and PTY ownership for the external extension qualification."""
from contextlib import contextmanager
import fcntl
import json
import os
from pathlib import Path
import pty
import select
import shutil
import socket
import struct
import subprocess
import termios
import time


def until(read, predicate, description, seconds=20):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        value = read()
        if predicate(value):
            return value
        time.sleep(0.05)
    raise AssertionError("timed out: " + description + "; last observation: " + repr(value)[:1000])


def stop(child):
    # Only the Popen PID this driver started. Never kill by port/name/pattern.
    if child.poll() is None:
        child.terminate()
        try:
            child.wait(timeout=5)
        except subprocess.TimeoutExpired:
            child.kill()
            child.wait(timeout=5)


def clean_environment(root):
    env = {"PATH": os.environ["PATH"], "LANG": "C.UTF-8", "SHELL": "/bin/sh",
           "TERM": "xterm-256color", "PYTHONDONTWRITEBYTECODE": "1", "GIT_TERMINAL_PROMPT": "0",
           "TMPDIR": str(root),
           # A released phux newer than this build puts up an update toast
           # that takes the first key typed into an attached client.
           "PHUX_NO_UPDATE_CHECK": "1"}
    for key in ("HOME", "XDG_CONFIG_HOME", "XDG_STATE_HOME", "XDG_DATA_HOME",
                "XDG_CACHE_HOME", "XDG_RUNTIME_DIR"):
        path = root / key
        path.mkdir(mode=0o700, parents=True, exist_ok=True)
        env[key] = str(path)
    return env


class Private:
    def __init__(self, root, phux, source, output):
        self.root, self.phux, self.output = root, phux, output
        self.env = clean_environment(root)
        self.route = root / "p.sock"
        self.env["PHUX_SOCKET"] = str(self.route)
        self.env["PHUX_PROFILE"] = "extension-qualification"
        self.cli = [str(phux), "--socket", str(self.route)]
        self.sources = {}
        for name in ("external-picker", "agent-sidecar"):
            destination = root / name
            shutil.copytree(source / name, destination, ignore=shutil.ignore_patterns("__pycache__"))
            self.sources[name] = destination

    def run(self, *args, success=True):
        # Local-only verbs reject --socket; the private environment gives server
        # verbs their route without forwarding ambient caller identity to actions.
        result = subprocess.run([str(self.phux), *map(str, args)], env=self.env, cwd=self.root,
                                capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=40)
        with (self.output / "cli.jsonl").open("a") as log:
            log.write(json.dumps({"argv": list(map(str, args)), "code": result.returncode,
                                  "stdout": result.stdout, "stderr": result.stderr}) + "\n")
        if (result.returncode == 0) != success:
            raise AssertionError((args, result.returncode, result.stdout, result.stderr))
        return result

    def json(self, *args, success=True):
        result = self.run(*args, success=success)
        return json.loads(result.stdout)

    def install(self):
        for path in self.sources.values():
            self.run("plugin", "validate", path, "--json")
            self.run("plugin", "install", path, "--json")

    def expected_state(self, plugin_id):
        # Normative paths.rs identity encoding, with this driver's explicit profile.
        return (Path(self.env["XDG_STATE_HOME"]) / "phux-extension-qualification" /
                "plugin-state" / ("id-" + plugin_id.encode().hex()))

    def plugin_state(self, plugin_id):
        component = "id-" + plugin_id.encode().hex()
        roots = list(Path(self.env["XDG_STATE_HOME"]).rglob(component))
        roots = [path for path in roots if path.parent.name == "plugin-state"]
        if len(roots) != 1:
            raise AssertionError("expected one runtime-created plugin state directory: " + repr(roots))
        return roots[0]

    def receipt(self):
        try:
            path = self.plugin_state("com.phux.example.agent-sidecar") / "qualification.json"
            return json.loads(path.read_text())
        except (AssertionError, FileNotFoundError):
            return {}

    @contextmanager
    def server(self):
        log_path = self.output / "server.log"
        with log_path.open("wb") as log:
            child = subprocess.Popen([*self.cli, "server", "--session", "bootstrap", "--exit-after-idle", "120"],
                                     env=self.env, cwd=self.root, stdin=subprocess.DEVNULL, stdout=log, stderr=log)
            try:
                until(lambda: accepting(self.route), bool, "private server socket")
                yield
            finally:
                stop(child)
                self.save_state()

    def save_state(self):
        # Only known private fixture data, never arbitrary config, tokens or code.
        root = Path(self.env["XDG_STATE_HOME"])
        for name in ("worker.json", "preferences.json", "qualification.json", "negative.json"):
            for index, source in enumerate(root.rglob(name)):
                if index == 8:
                    break
                self.save_evidence(source, self.output / "state" / source.relative_to(root), 262144)
        for name in ("seed.input", "peer.input"):
            self.save_evidence(self.root / name, self.output / name, 65536)

    @staticmethod
    def save_evidence(source, destination, limit):
        if source.is_symlink():
            return
        try:
            with source.open("rb") as stream:
                data = stream.read(limit + 1)
        except FileNotFoundError:
            return
        if len(data) > limit:
            return  # Never truncate into apparently complete JSON/input evidence.
        destination.parent.mkdir(parents=True, exist_ok=True)
        destination.write_bytes(data)


def accepting(path):
    with socket.socket(socket.AF_UNIX) as client:
        try:
            client.connect(str(path))
            return True
        except (FileNotFoundError, ConnectionRefusedError):
            return False


class Terminal:
    def __init__(self, private, name):
        self.path = private.output / (name + ".ansi")
        self.log = self.path.open("wb")
        primary, secondary = pty.openpty()
        self.fd = primary
        fcntl.ioctl(secondary, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 140, 0, 0))
        try:
            self.child = subprocess.Popen([*private.cli, "attach", "work"], cwd=private.root, env=private.env,
                                          stdin=secondary, stdout=secondary, stderr=secondary, start_new_session=True)
        except BaseException:
            os.close(primary)
            self.log.close()
            raise
        finally:
            os.close(secondary)
        self.seen = b""

    def drain(self):
        while select.select([self.fd], [], [], 0)[0]:
            try:
                data = os.read(self.fd, 65536)
            except OSError:
                break
            if not data:
                break
            self.log.write(data)
            self.log.flush()
            self.seen = (self.seen + data)[-262144:]
        return self.seen

    def wait(self, text):
        return until(self.drain, lambda value: text.encode() in value, text)

    def send(self, data):
        self.drain()
        self.seen = b""
        os.write(self.fd, data)

    def close(self):
        stop(self.child)
        self.drain()
        os.close(self.fd)
        self.log.close()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()
