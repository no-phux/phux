"""Host discovery, command execution (local + SSH), and persistent path mapping."""

from __future__ import annotations

import base64
from dataclasses import dataclass
import json
import os
from pathlib import Path
import posixpath
import re
import shlex
import shutil
import socket
import subprocess
import tempfile
from typing import Optional
from urllib.parse import urlparse
import uuid

ACTION_SOCKET_SENTINEL = "/dev/null/phux-action.sock"
REMOTE_PATH_PREFIX = (
    "$HOME/.local/bin:$HOME/bin:$HOME/.opencode/bin:$HOME/.bun/bin:"
    "$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:/opt/phux/bin"
)
_ENV_KEY_RE = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*$")
_SSH_BAD_CHARS_RE = re.compile(r"[\s\x00-\x1f\x7f]")


def _validate_ssh_dest(dest: str) -> str:
    """Reject empty, option-like, or control/whitespace-bearing SSH destinations."""
    if not isinstance(dest, str) or not dest:
        raise ValueError("SSH destination must be a non-empty string")
    if dest.startswith("-"):
        raise ValueError(f"SSH destination must not start with '-': {dest!r}")
    if _SSH_BAD_CHARS_RE.search(dest):
        raise ValueError(
            f"SSH destination must not contain whitespace or control characters: {dest!r}"
        )
    return dest


@dataclass(frozen=True)
class CmdResult:
    """Result of executing a command on a host."""

    code: int
    stdout: bytes
    stderr: bytes

    @property
    def ok(self) -> bool:
        return self.code == 0

    @property
    def stdout_text(self) -> str:
        return self.stdout.decode("utf-8", errors="replace")

    @property
    def stderr_text(self) -> str:
        return self.stderr.decode("utf-8", errors="replace")


@dataclass(frozen=True)
class HostSpec:
    """Specification for a local or remote phux host."""

    name: str
    local: bool
    ssh: Optional[str] = None
    role: Optional[str] = None
    endpoint: Optional[str] = None

    def ssh_target(self) -> str:
        """Return the SSH destination string for this host."""
        if self.ssh:
            return self.ssh
        if self.endpoint and self.endpoint.startswith("ssh://"):
            parsed = urlparse(self.endpoint)
            if parsed.hostname:
                user_part = f"{parsed.username}@" if parsed.username else ""
                return f"{user_part}{parsed.hostname}"
        return self.name

    def ssh_port(self) -> Optional[int]:
        """Return an explicit SSH port when declared by an ssh:// endpoint."""
        if self.endpoint and self.endpoint.startswith("ssh://"):
            parsed = urlparse(self.endpoint)
            if parsed.port:
                return parsed.port
        return None


def resolve_phux_bin(explicit: Optional[str] = None) -> str:
    """Locate the phux binary using PHUX_BIN and standard install paths."""
    if explicit:
        return explicit
    env_bin = os.environ.get("PHUX_BIN")
    if env_bin:
        return env_bin
    candidates = [
        "phux",
        os.path.expanduser("~/.local/bin/phux"),
        os.path.expanduser("~/bin/phux"),
        "/opt/homebrew/bin/phux",
        "/usr/local/bin/phux",
        "/opt/phux/bin/phux",
    ]
    for candidate in candidates:
        found = shutil.which(candidate)
        if found:
            return found
    return "phux"


class HostExecutor:
    """Abstract interface for running commands and file operations on a host."""

    spec: HostSpec

    def run(
        self,
        argv: list[str],
        cwd: Optional[str] = None,
        stdin_bytes: Optional[bytes] = None,
        timeout: int = 60,
        env_extra: Optional[dict[str, str]] = None,
    ) -> CmdResult:
        raise NotImplementedError

    def read_file(self, path: str) -> bytes:
        raise NotImplementedError

    def write_file(self, path: str, data: bytes, mode: int = 0o600) -> None:
        raise NotImplementedError

    def mkdir_p(self, path: str) -> None:
        raise NotImplementedError

    def exists(self, path: str) -> bool:
        raise NotImplementedError

    def home_dir(self) -> str:
        raise NotImplementedError

    def state_home(self) -> str:
        return posixpath.join(self.home_dir(), ".local", "state")

    def run_phux(
        self,
        args: list[str],
        stdin_bytes: Optional[bytes] = None,
        timeout: int = 30,
    ) -> CmdResult:
        raise NotImplementedError


class LocalExecutor(HostExecutor):
    """Execute commands and filesystem operations on the local machine."""

    def __init__(
        self,
        spec: HostSpec,
        phux_bin: Optional[str] = None,
        phux_socket: Optional[str] = None,
    ) -> None:
        self.spec = spec
        self.phux_bin = resolve_phux_bin(phux_bin)
        self.phux_socket = phux_socket

    def run(
        self,
        argv: list[str],
        cwd: Optional[str] = None,
        stdin_bytes: Optional[bytes] = None,
        timeout: int = 60,
        env_extra: Optional[dict[str, str]] = None,
    ) -> CmdResult:
        env = os.environ.copy()
        if env_extra:
            env.update(env_extra)
        try:
            proc = subprocess.run(
                argv,
                cwd=cwd,
                input=stdin_bytes,
                capture_output=True,
                timeout=timeout,
                env=env,
                check=False,
            )
            return CmdResult(proc.returncode, proc.stdout, proc.stderr)
        except FileNotFoundError as exc:
            return CmdResult(127, b"", str(exc).encode("utf-8", errors="replace"))
        except subprocess.TimeoutExpired as exc:
            out = exc.stdout if isinstance(exc.stdout, bytes) else b""
            err = exc.stderr if isinstance(exc.stderr, bytes) else b""
            msg = f"command timed out after {timeout}s: {' '.join(argv)}".encode("utf-8")
            return CmdResult(124, out, err + (b"\n" if err else b"") + msg)

    def read_file(self, path: str) -> bytes:
        return Path(path).read_bytes()

    def write_file(self, path: str, data: bytes, mode: int = 0o600) -> None:
        target = Path(path)
        target.parent.mkdir(parents=True, exist_ok=True)
        fd, tmp_name = tempfile.mkstemp(prefix=".teleport-", dir=str(target.parent))
        try:
            with os.fdopen(fd, "wb") as handle:
                handle.write(data)
            os.chmod(tmp_name, mode)
            os.replace(tmp_name, target)
        except BaseException:
            if os.path.exists(tmp_name):
                os.unlink(tmp_name)
            raise

    def mkdir_p(self, path: str) -> None:
        Path(path).mkdir(parents=True, exist_ok=True)

    def exists(self, path: str) -> bool:
        return os.path.exists(path)

    def home_dir(self) -> str:
        return os.path.expanduser("~")

    def state_home(self) -> str:
        xdg = os.environ.get("XDG_STATE_HOME", "").strip()
        if xdg:
            return xdg
        return posixpath.join(self.home_dir(), ".local", "state")

    def run_phux(
        self,
        args: list[str],
        stdin_bytes: Optional[bytes] = None,
        timeout: int = 30,
    ) -> CmdResult:
        env = os.environ.copy()
        sock = self.phux_socket or os.environ.get("TELEPORT_PHUX_SOCKET")
        if sock:
            env["PHUX_SOCKET"] = sock
        elif env.get("PHUX_SOCKET") == ACTION_SOCKET_SENTINEL:
            env.pop("PHUX_SOCKET", None)
        try:
            proc = subprocess.run(
                [self.phux_bin, *args],
                input=stdin_bytes,
                capture_output=True,
                timeout=timeout,
                env=env,
                check=False,
            )
            return CmdResult(proc.returncode, proc.stdout, proc.stderr)
        except FileNotFoundError as exc:
            return CmdResult(127, b"", str(exc).encode("utf-8", errors="replace"))
        except subprocess.TimeoutExpired as exc:
            out = exc.stdout if isinstance(exc.stdout, bytes) else b""
            err = exc.stderr if isinstance(exc.stderr, bytes) else b""
            msg = f"phux timed out after {timeout}s".encode("utf-8")
            return CmdResult(124, out, err + (b"\n" if err else b"") + msg)


def _format_env_prefix(env_extra: Optional[dict[str, str]]) -> str:
    if not env_extra:
        return ""
    parts: list[str] = []
    for key, value in env_extra.items():
        if not _ENV_KEY_RE.match(key):
            raise ValueError(f"invalid environment variable name: {key!r}")
        parts.append(f"{key}={shlex.quote(value)}")
    return " ".join(parts) + " "


class SshExecutor(HostExecutor):
    """Execute commands and file operations on a remote host via SSH."""

    def __init__(self, spec: HostSpec, ssh_bin: Optional[str] = None) -> None:
        self.spec = spec
        self.ssh_dest = _validate_ssh_dest(spec.ssh_target())
        self.ssh_bin = ssh_bin or os.environ.get("PHUX_SSH") or "ssh"
        self._cached_home: Optional[str] = None
        self._cached_state_home: Optional[str] = None

    def _ssh_argv(self, remote_argv: list[str]) -> list[str]:
        dest = _validate_ssh_dest(self.ssh_dest)
        argv = [
            self.ssh_bin,
            "-o",
            "BatchMode=yes",
            "-o",
            "ConnectTimeout=10",
        ]
        port = self.spec.ssh_port()
        if port is not None:
            argv.extend(["-p", str(port)])
        argv.extend(["--", dest, *remote_argv])
        return argv

    @staticmethod
    def _build_stdin_wrapper(shell_script: str, stdin_bytes: Optional[bytes]) -> bytes:
        if stdin_bytes is None:
            return f"(\n{shell_script}\n) </dev/null\n".encode("utf-8")
        marker = f"__PHUX_TELEPORT_B64_{uuid.uuid4().hex}__"
        b64_payload = base64.encodebytes(stdin_bytes).decode("ascii")
        wrapper = (
            "if base64 -d </dev/null >/dev/null 2>&1; then\n"
            "  _phux_b64() { base64 -d; }\n"
            "else\n"
            "  _phux_b64() { base64 -D; }\n"
            "fi\n"
            "_phux_run() {\n"
            f"{shell_script}\n"
            "}\n"
            f"_phux_b64 <<'{marker}' | _phux_run\n"
            f"{b64_payload}"
            f"{marker}\n"
        )
        return wrapper.encode("utf-8")

    def _exec_remote_shell(
        self,
        shell_script: str,
        stdin_bytes: Optional[bytes] = None,
        timeout: int = 60,
    ) -> CmdResult:
        # Invoke `sh -s` with zero remote-shell metacharacters so bash, zsh,
        # fish, csh, and dash login shells all hand the POSIX script to `sh`.
        argv = self._ssh_argv(["sh", "-s"])
        payload = self._build_stdin_wrapper(shell_script, stdin_bytes)
        try:
            proc = subprocess.run(
                argv,
                input=payload,
                capture_output=True,
                timeout=timeout,
                check=False,
            )
            return CmdResult(proc.returncode, proc.stdout, proc.stderr)
        except FileNotFoundError as exc:
            return CmdResult(127, b"", str(exc).encode("utf-8", errors="replace"))
        except subprocess.TimeoutExpired as exc:
            out = exc.stdout if isinstance(exc.stdout, bytes) else b""
            err = exc.stderr if isinstance(exc.stderr, bytes) else b""
            msg = f"ssh command timed out after {timeout}s".encode("utf-8")
            return CmdResult(124, out, err + (b"\n" if err else b"") + msg)

    def run(
        self,
        argv: list[str],
        cwd: Optional[str] = None,
        stdin_bytes: Optional[bytes] = None,
        timeout: int = 60,
        env_extra: Optional[dict[str, str]] = None,
    ) -> CmdResult:
        cmd_str = " ".join(shlex.quote(arg) for arg in argv)
        env_str = _format_env_prefix(env_extra)
        prefix = f'PATH="{REMOTE_PATH_PREFIX}:$PATH"; export PATH; '
        if cwd:
            script = f"{prefix}cd -- {shlex.quote(cwd)} && {env_str}exec {cmd_str}"
        else:
            script = f"{prefix}{env_str}exec {cmd_str}"
        return self._exec_remote_shell(script, stdin_bytes=stdin_bytes, timeout=timeout)

    def read_file(self, path: str) -> bytes:
        res = self._exec_remote_shell(f"cat -- {shlex.quote(path)}")
        if not res.ok:
            raise FileNotFoundError(
                f"remote read failed for {self.spec.name}:{path}: {res.stderr_text.strip()}"
            )
        return res.stdout

    def write_file(self, path: str, data: bytes, mode: int = 0o600) -> None:
        parent = os.path.dirname(path) or "."
        tmp_path = f"{path}.teleport.{uuid.uuid4().hex[:8]}"
        octal_mode = f"{mode & 0o777:04o}"
        script = (
            f"mkdir -p -- {shlex.quote(parent)} && "
            f"umask 077 && "
            f"cat > {shlex.quote(tmp_path)} && "
            f"chmod {octal_mode} {shlex.quote(tmp_path)} && "
            f"mv -f -- {shlex.quote(tmp_path)} {shlex.quote(path)}"
        )
        res = self._exec_remote_shell(script, stdin_bytes=data)
        if not res.ok:
            self._exec_remote_shell(f"rm -f -- {shlex.quote(tmp_path)}")
            raise OSError(
                f"remote write failed for {self.spec.name}:{path}: {res.stderr_text.strip()}"
            )

    def mkdir_p(self, path: str) -> None:
        res = self._exec_remote_shell(f"mkdir -p -- {shlex.quote(path)}")
        if not res.ok:
            raise OSError(
                f"remote mkdir failed for {self.spec.name}:{path}: {res.stderr_text.strip()}"
            )

    def exists(self, path: str) -> bool:
        res = self._exec_remote_shell(f"test -e {shlex.quote(path)}")
        return res.ok

    def home_dir(self) -> str:
        if self._cached_home is None:
            res = self._exec_remote_shell('printf "%s" "$HOME"')
            if not res.ok or not res.stdout_text.strip():
                raise RuntimeError(
                    f"unable to resolve $HOME on {self.spec.name}: {res.stderr_text.strip()}"
                )
            self._cached_home = res.stdout_text.strip()
        return self._cached_home

    def state_home(self) -> str:
        if self._cached_state_home is None:
            res = self._exec_remote_shell(
                'if [ -n "${XDG_STATE_HOME:-}" ]; then printf "%s" "$XDG_STATE_HOME"; '
                'else printf "%s/.local/state" "$HOME"; fi'
            )
            if res.ok and res.stdout_text.strip():
                self._cached_state_home = res.stdout_text.strip()
            else:
                self._cached_state_home = posixpath.join(self.home_dir(), ".local", "state")
        return self._cached_state_home

    def run_phux(
        self,
        args: list[str],
        stdin_bytes: Optional[bytes] = None,
        timeout: int = 30,
    ) -> CmdResult:
        cmd_str = " ".join(shlex.quote(arg) for arg in args)
        script = (
            f'PATH="{REMOTE_PATH_PREFIX}:$PATH"; export PATH; '
            f'if [ "${{PHUX_SOCKET:-}}" = "{ACTION_SOCKET_SENTINEL}" ]; then unset PHUX_SOCKET; fi; '
            f"exec phux {cmd_str}"
        )
        return self._exec_remote_shell(script, stdin_bytes=stdin_bytes, timeout=timeout)


def host_identity(executor: HostExecutor) -> str:
    """Return a stable host+instance identity string to detect same-host aliases."""
    status = executor.run_phux(["status", "--json"], timeout=15)
    if status.ok and status.stdout_text.strip():
        try:
            payload = json.loads(status.stdout_text)
        except json.JSONDecodeError:
            payload = None
        if isinstance(payload, dict):
            host = payload.get("host")
            sock = payload.get("socket")
            if isinstance(host, str) and host.strip() and isinstance(sock, str) and sock.strip():
                return f"phux:{host.strip()}|{sock.strip()}"
    uname = executor.run(["uname", "-n"], timeout=10)
    node = uname.stdout_text.strip() if (uname.ok and uname.stdout_text.strip()) else executor.spec.name
    return f"host:{node}|{executor.home_dir()}"


def make_executor(
    spec: HostSpec,
    phux_bin: Optional[str] = None,
    phux_socket: Optional[str] = None,
) -> HostExecutor:
    """Create a LocalExecutor or SshExecutor for a HostSpec."""
    if spec.local:
        return LocalExecutor(spec, phux_bin=phux_bin, phux_socket=phux_socket)
    return SshExecutor(spec)


def _default_local_name() -> str:
    host = socket.gethostname().split(".")[0].strip()
    return host or "local"


def _parse_local_name(payload: dict, fallback: str) -> str:
    local_obj = payload.get("local")
    if isinstance(local_obj, dict) and isinstance(local_obj.get("name"), str):
        name = local_obj["name"].strip()
        if name:
            return name
    return fallback


def _parse_host_entry(entry: object, local_name: str) -> Optional[HostSpec]:
    if not isinstance(entry, dict):
        return None
    raw_name = entry.get("name")
    if not isinstance(raw_name, str) or not raw_name.strip():
        return None
    name = raw_name.strip()
    return HostSpec(
        name=name,
        local=(name == local_name),
        ssh=entry.get("ssh") if isinstance(entry.get("ssh"), str) else None,
        role=entry.get("role") if isinstance(entry.get("role"), str) else None,
        endpoint=entry.get("endpoint") if isinstance(entry.get("endpoint"), str) else None,
    )


def discover_hosts(
    phux_bin: Optional[str] = None,
    executor: Optional[HostExecutor] = None,
) -> tuple[str, dict[str, HostSpec]]:
    """Discover local host name and registered phux hosts via `phux host ls --json`."""
    local_name = _default_local_name()
    hosts: dict[str, HostSpec] = {}
    if executor is None:
        executor = LocalExecutor(HostSpec(name=local_name, local=True), phux_bin=phux_bin)
    res = executor.run_phux(["host", "ls", "--json"])
    payload: dict = {}
    if res.ok and res.stdout_text.strip():
        try:
            decoded = json.loads(res.stdout_text)
            if isinstance(decoded, dict):
                payload = decoded
        except json.JSONDecodeError:
            payload = {}
    local_name = _parse_local_name(payload, local_name)
    raw_hosts = payload.get("hosts")
    if isinstance(raw_hosts, list):
        for entry in raw_hosts:
            spec = _parse_host_entry(entry, local_name)
            if spec and (spec.name not in hosts or spec.role == "remote"):
                hosts[spec.name] = spec
    hosts.setdefault(local_name, HostSpec(name=local_name, local=True))
    return local_name, hosts


def resolve_host(
    spec_name: str,
    is_local: bool,
    local_name: str,
    hosts: dict[str, HostSpec],
) -> HostSpec:
    """Resolve a host name or SSH target into a HostSpec."""
    cleaned = (spec_name or "").strip()
    if is_local or cleaned in ("", "local", local_name):
        return HostSpec(name=local_name, local=True)
    if cleaned in hosts:
        return hosts[cleaned]
    return HostSpec(name=cleaned, local=False, ssh=cleaned)


class PathMapStore:
    """Persistent mapping of source paths and git remotes to target paths."""

    def __init__(self, state_dir: Optional[str | Path] = None) -> None:
        base = state_dir or os.environ.get("PHUX_PLUGIN_STATE")
        if not base:
            xdg = os.environ.get("XDG_STATE_HOME", "").strip()
            state_root = xdg if xdg else os.path.expanduser("~/.local/state")
            base = os.path.join(state_root, "phux", "plugins", "com.phux.teleport")
        self.state_dir = Path(base)
        self.file_path = self.state_dir / "path-map.json"
        self.paths: dict[str, str] = {}
        self.remotes: dict[str, str] = {}
        self.load()

    def load(self) -> None:
        """Load persisted path mappings if the state file exists."""
        if not self.file_path.exists():
            return
        try:
            data = json.loads(self.file_path.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            return
        if isinstance(data, dict):
            raw_paths = data.get("paths")
            raw_remotes = data.get("remotes")
            if isinstance(raw_paths, dict):
                self.paths = {
                    str(k): str(v)
                    for k, v in raw_paths.items()
                    if isinstance(k, str) and isinstance(v, str)
                }
            if isinstance(raw_remotes, dict):
                self.remotes = {
                    str(k): str(v)
                    for k, v in raw_remotes.items()
                    if isinstance(k, str) and isinstance(v, str)
                }

    def save(self) -> None:
        """Atomically persist path mappings to disk."""
        self.state_dir.mkdir(parents=True, exist_ok=True)
        payload = json.dumps(
            {"version": 1, "paths": self.paths, "remotes": self.remotes},
            indent=2,
            sort_keys=True,
        ).encode("utf-8")
        fd, tmp_name = tempfile.mkstemp(prefix=".path-map-", dir=str(self.state_dir))
        try:
            with os.fdopen(fd, "wb") as handle:
                handle.write(payload)
            os.chmod(tmp_name, 0o600)
            os.replace(tmp_name, self.file_path)
        except BaseException:
            if os.path.exists(tmp_name):
                os.unlink(tmp_name)
            raise

    @staticmethod
    def _path_key(src_host: str, src_path: str, dst_host: str) -> str:
        return f"{src_host}\t{src_path}\t{dst_host}"

    @staticmethod
    def _remote_key(dst_host: str, norm_remote: str) -> str:
        return f"{dst_host}\t{norm_remote}"

    def get_path(self, src_host: str, src_path: str, dst_host: str) -> Optional[str]:
        return self.paths.get(self._path_key(src_host, src_path, dst_host))

    def set_path(
        self, src_host: str, src_path: str, dst_host: str, dst_path: str
    ) -> None:
        self.paths[self._path_key(src_host, src_path, dst_host)] = dst_path

    def get_remote(self, dst_host: str, norm_remote: str) -> Optional[str]:
        return self.remotes.get(self._remote_key(dst_host, norm_remote))

    def set_remote(self, dst_host: str, norm_remote: str, dst_root: str) -> None:
        self.remotes[self._remote_key(dst_host, norm_remote)] = dst_root
