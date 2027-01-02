"""Agent conversation adapters and git repository synchronization."""

from __future__ import annotations

from dataclasses import dataclass, field
import fnmatch
import io
import json
import os
from pathlib import Path, PurePosixPath
import posixpath
import re
import shlex
import shutil
import tarfile
import tempfile
import time
from typing import Optional
from urllib.parse import urlparse, urlunparse
import uuid

from hosts import HostExecutor, LocalExecutor, PathMapStore

COMMON_SHELLS = frozenset(
    {
        "",
        "sh",
        "bash",
        "zsh",
        "fish",
        "dash",
        "ksh",
        "tcsh",
        "csh",
        "nu",
        "nushell",
        "elvish",
        "xonsh",
    }
)

NOTABLE_IGNORED_PATTERNS = (
    ".env",
    ".env.*",
    ".dev.vars",
    ".dev.vars.*",
    "*.local.env",
)

DEFAULT_WORKSPACE_SUBDIRS = ("workspace", "code", "projects", "src", "dev", "repos")
_NATIVE_ID_RE = re.compile(r"^[A-Za-z0-9_.:@-]{1,128}$")
_GIT_URL_BAD_CHARS_RE = re.compile(r"[\x00-\x1f\x7f]")
_SKIP_SCAN_DIRS = frozenset(
    {".teleport-worktrees", ".git", "node_modules", "target", ".cache", ".local", ".venv"}
)


@dataclass
class PaneInfo:
    """Normalized metadata for a terminal pane in a phux session."""

    pane_id: str
    tab_id: str
    title: str
    cwd: str
    program: str
    state: str = "unknown"
    provider: Optional[str] = None
    native_id: Optional[str] = None
    scrollback: Optional[str] = None
    git_root: Optional[str] = None
    git_rel: Optional[str] = None


@dataclass
class AgentBundle:
    """Captured agent conversation or shell payload staged locally."""

    adapter: str
    provider: Optional[str]
    native_id: Optional[str]
    src_cwd: str
    payload_path: Optional[str] = None
    metadata: dict[str, str] = field(default_factory=dict)
    warnings: list[str] = field(default_factory=list)
    failed: bool = False


@dataclass
class RestoreResult:
    """Outcome of restoring an adapter payload on the target host."""

    command: list[str] = field(default_factory=list)
    warnings: list[str] = field(default_factory=list)
    notes: list[str] = field(default_factory=list)
    failed: bool = False


def validate_native_id(native_id: str) -> str:
    """Validate an agent native session ID before filesystem or CLI use."""
    if not isinstance(native_id, str) or not native_id:
        raise ValueError("native_id must be a non-empty string")
    if native_id.startswith("-") or native_id in (".", "..") or ".." in native_id:
        raise ValueError(f"invalid native_id: {native_id!r}")
    if not _NATIVE_ID_RE.match(native_id):
        raise ValueError(f"invalid native_id: {native_id!r}")
    return native_id


def _safe_filename(value: str) -> str:
    cleaned = re.sub(r"[^A-Za-z0-9._-]", "_", value).strip("._")
    return cleaned or "item"


def encode_claude_project_dir(path: str) -> str:
    """Encode a filesystem path into Claude Code's ~/.claude/projects directory name."""
    return re.sub(r"[^A-Za-z0-9-]", "-", path)


def _rewrite_cwd_value(value: str, src_cwd: str, dst_cwd: str) -> str:
    src = src_cwd.rstrip("/")
    dst = dst_cwd.rstrip("/")
    if not src or not dst:
        return value
    if value == src:
        return dst
    if value.startswith(src + "/"):
        return dst + value[len(src) :]
    return value


def _rewrite_record_cwd(
    obj: dict, src_cwd: str, dst_cwd: str, *, include_payload_cwd: bool
) -> bool:
    changed = False
    if isinstance(obj.get("cwd"), str):
        new_val = _rewrite_cwd_value(obj["cwd"], src_cwd, dst_cwd)
        if new_val != obj["cwd"]:
            obj["cwd"] = new_val
            changed = True
    if include_payload_cwd:
        payload = obj.get("payload")
        if isinstance(payload, dict) and isinstance(payload.get("cwd"), str):
            new_val = _rewrite_cwd_value(payload["cwd"], src_cwd, dst_cwd)
            if new_val != payload["cwd"]:
                payload["cwd"] = new_val
                changed = True
    return changed


def rewrite_jsonl_cwd(
    raw_bytes: bytes,
    src_cwd: str,
    dst_cwd: str,
    *,
    include_payload_cwd: bool = False,
) -> bytes:
    """Rewrite cwd fields in a JSONL transcript, splitting strictly on LF (b'\\n')."""
    if not raw_bytes:
        return raw_bytes
    trailing_nl = raw_bytes.endswith(b"\n")
    body = raw_bytes[:-1] if trailing_nl else raw_bytes
    out_lines: list[bytes] = []
    for raw_line in body.split(b"\n"):
        had_cr = raw_line.endswith(b"\r")
        core = raw_line[:-1] if had_cr else raw_line
        if not core.strip():
            out_lines.append(raw_line)
            continue
        try:
            obj = json.loads(core.decode("utf-8"))
        except (UnicodeDecodeError, json.JSONDecodeError):
            out_lines.append(raw_line)
            continue
        if isinstance(obj, dict) and _rewrite_record_cwd(
            obj, src_cwd, dst_cwd, include_payload_cwd=include_payload_cwd
        ):
            rebuilt = json.dumps(obj, ensure_ascii=False).encode("utf-8")
            out_lines.append(rebuilt + (b"\r" if had_cr else b""))
        else:
            out_lines.append(raw_line)
    result = b"\n".join(out_lines)
    if trailing_nl:
        result += b"\n"
    return result


def rewrite_claude_jsonl(raw_bytes: bytes, src_cwd: str, dst_cwd: str) -> bytes:
    """Rewrite top-level `cwd` fields in a Claude Code JSONL transcript."""
    return rewrite_jsonl_cwd(raw_bytes, src_cwd, dst_cwd, include_payload_cwd=False)


def rewrite_codex_jsonl(raw_bytes: bytes, src_cwd: str, dst_cwd: str) -> bytes:
    """Rewrite `payload.cwd` (and top-level `cwd`) fields in a Codex rollout JSONL."""
    return rewrite_jsonl_cwd(raw_bytes, src_cwd, dst_cwd, include_payload_cwd=True)


def _write_transcript_safe(
    dest_file: str,
    rewritten: bytes,
    source_file: Optional[str],
    dst_exec: HostExecutor,
    *,
    same_host: bool,
    replace: bool,
    warnings: list[str],
    notes: list[str],
) -> None:
    if (
        same_host
        and source_file
        and posixpath.normpath(dest_file) == posixpath.normpath(source_file)
    ):
        notes.append("Same-host transcript kept in place")
        return
    if dst_exec.exists(dest_file):
        existing = dst_exec.read_file(dest_file)
        if existing == rewritten:
            notes.append(f"Destination transcript already matches: {dest_file}")
            return
        if not replace:
            warnings.append(
                f"Destination transcript already exists and differs; kept destination copy "
                f"(use --replace to overwrite): {dest_file}"
            )
            return
        ts = time.strftime("%Y%m%dT%H%M%SZ", time.gmtime())
        backup_path = f"{dest_file}.teleport-bak-{ts}"
        if dst_exec.exists(backup_path):
            backup_path = f"{backup_path}-{uuid.uuid4().hex[:6]}"
        dst_exec.write_file(backup_path, existing, mode=0o600)
        dst_exec.write_file(dest_file, rewritten, mode=0o600)
        warnings.append(f"Backed up existing transcript to {backup_path}")
        return
    dst_exec.write_file(dest_file, rewritten, mode=0o600)


class AgentAdapter:
    """Base interface for capturing and restoring a pane's agent or shell state."""

    name: str = "base"

    def matches(self, pane: PaneInfo) -> bool:
        raise NotImplementedError

    def capture(
        self,
        pane: PaneInfo,
        src_exec: HostExecutor,
        staging_dir: Path,
        *,
        include_scrollback: bool = True,
    ) -> AgentBundle:
        raise NotImplementedError

    def restore(
        self,
        bundle: AgentBundle,
        mapped_cwd: str,
        dst_exec: HostExecutor,
        *,
        session_name: str = "session",
        pane_index: int = 0,
        same_host: bool = False,
        replace: bool = False,
    ) -> RestoreResult:
        raise NotImplementedError


class OpenCodeAdapter(AgentAdapter):
    """Capture and restore OpenCode sessions via `opencode session export/import`."""

    name = "opencode"

    def matches(self, pane: PaneInfo) -> bool:
        provider = (pane.provider or "").strip().lower()
        return provider in ("opencode", "open_code") and bool(pane.native_id)

    def capture(
        self,
        pane: PaneInfo,
        src_exec: HostExecutor,
        staging_dir: Path,
        *,
        include_scrollback: bool = True,
    ) -> AgentBundle:
        native_id = validate_native_id(pane.native_id or "")
        res = src_exec.run(["opencode", "session", "export", native_id], timeout=60)
        if not res.ok or not res.stdout.strip():
            msg = (
                f"opencode session export {native_id} failed on {src_exec.spec.name}: "
                f"{res.stderr_text.strip() or f'exit {res.code}'}"
            )
            return AgentBundle(
                adapter=self.name,
                provider="opencode",
                native_id=native_id,
                src_cwd=pane.cwd,
                warnings=[msg],
                failed=True,
            )
        staged = staging_dir / f"opencode-{_safe_filename(native_id)}.json"
        staged.write_bytes(res.stdout)
        return AgentBundle(
            adapter=self.name,
            provider="opencode",
            native_id=native_id,
            src_cwd=pane.cwd,
            payload_path=str(staged),
        )

    def restore(
        self,
        bundle: AgentBundle,
        mapped_cwd: str,
        dst_exec: HostExecutor,
        *,
        session_name: str = "session",
        pane_index: int = 0,
        same_host: bool = False,
        replace: bool = False,
    ) -> RestoreResult:
        del session_name, pane_index, same_host, replace
        warnings = list(bundle.warnings)
        if bundle.failed or not bundle.payload_path or not bundle.native_id:
            return RestoreResult(command=[], warnings=warnings, failed=True)
        native_id = validate_native_id(bundle.native_id)
        data = Path(bundle.payload_path).read_bytes()
        dst_home = dst_exec.home_dir()
        tmp_path = posixpath.join(
            dst_home,
            ".cache",
            "phux-teleport",
            f"opencode-import-{uuid.uuid4().hex[:12]}.json",
        )
        try:
            dst_exec.write_file(tmp_path, data, mode=0o600)
            res = dst_exec.run(
                ["opencode", "session", "import", "--directory", mapped_cwd, tmp_path],
                timeout=60,
            )
            if not res.ok:
                err_text = res.stderr_text.strip()
                err_lower = err_text.lower()
                if "already exists" in err_lower or "409" in err_lower:
                    warnings.append(
                        f"OpenCode session {native_id} already exists on target; kept existing target session"
                    )
                    return RestoreResult(
                        command=["opencode", "--session", native_id],
                        warnings=warnings,
                    )
                warnings.append(
                    f"opencode session import failed on {dst_exec.spec.name}: "
                    f"{err_text or f'exit {res.code}'}"
                )
                return RestoreResult(command=[], warnings=warnings, failed=True)
        finally:
            dst_exec.run(["rm", "-f", "--", tmp_path], timeout=15)
        return RestoreResult(
            command=["opencode", "--session", native_id],
            warnings=warnings,
        )


def _find_claude_transcript(
    src_exec: HostExecutor, src_home: str, cwd: str, native_id: str
) -> Optional[str]:
    projects_root = posixpath.join(src_home, ".claude", "projects")
    exact = posixpath.join(
        projects_root, encode_claude_project_dir(cwd), f"{native_id}.jsonl"
    )
    if src_exec.exists(exact):
        return exact
    if isinstance(src_exec, LocalExecutor):
        root_path = Path(projects_root)
        if root_path.is_dir():
            for candidate in sorted(root_path.glob(f"*/{native_id}.jsonl")):
                if candidate.is_file():
                    return str(candidate)
        return None
    res = src_exec.run(
        ["find", projects_root, "-maxdepth", "2", "-type", "f", "-name", f"{native_id}.jsonl"],
        timeout=20,
    )
    if res.ok:
        for line in res.stdout_text.splitlines():
            line = line.strip()
            if line:
                return line
    return None


class ClaudeCodeAdapter(AgentAdapter):
    """Capture and restore Claude Code JSONL transcripts with cwd rewriting."""

    name = "claude"

    def matches(self, pane: PaneInfo) -> bool:
        provider = (pane.provider or "").strip().lower()
        return provider in ("claude", "claude-code", "claude_code") and bool(pane.native_id)

    def capture(
        self,
        pane: PaneInfo,
        src_exec: HostExecutor,
        staging_dir: Path,
        *,
        include_scrollback: bool = True,
    ) -> AgentBundle:
        del include_scrollback
        native_id = validate_native_id(pane.native_id or "")
        src_home = src_exec.home_dir()
        found = _find_claude_transcript(src_exec, src_home, pane.cwd, native_id)
        if not found:
            msg = (
                f"Claude transcript {native_id}.jsonl not found under "
                f"{src_home}/.claude/projects on {src_exec.spec.name}"
            )
            return AgentBundle(
                adapter=self.name,
                provider="claude",
                native_id=native_id,
                src_cwd=pane.cwd,
                warnings=[msg],
                failed=True,
            )
        raw = src_exec.read_file(found)
        staged = staging_dir / f"claude-{_safe_filename(native_id)}.jsonl"
        staged.write_bytes(raw)
        return AgentBundle(
            adapter=self.name,
            provider="claude",
            native_id=native_id,
            src_cwd=pane.cwd,
            payload_path=str(staged),
            metadata={"source_file": found},
        )

    def restore(
        self,
        bundle: AgentBundle,
        mapped_cwd: str,
        dst_exec: HostExecutor,
        *,
        session_name: str = "session",
        pane_index: int = 0,
        same_host: bool = False,
        replace: bool = False,
    ) -> RestoreResult:
        del session_name, pane_index
        warnings = list(bundle.warnings)
        notes: list[str] = []
        if bundle.failed or not bundle.payload_path or not bundle.native_id:
            return RestoreResult(command=[], warnings=warnings, failed=True)
        native_id = validate_native_id(bundle.native_id)
        raw = Path(bundle.payload_path).read_bytes()
        rewritten = rewrite_claude_jsonl(raw, bundle.src_cwd, mapped_cwd)
        dst_home = dst_exec.home_dir()
        dest_file = posixpath.join(
            dst_home,
            ".claude",
            "projects",
            encode_claude_project_dir(mapped_cwd),
            f"{native_id}.jsonl",
        )
        _write_transcript_safe(
            dest_file,
            rewritten,
            bundle.metadata.get("source_file"),
            dst_exec,
            same_host=same_host,
            replace=replace,
            warnings=warnings,
            notes=notes,
        )
        return RestoreResult(
            command=["claude", "--resume", native_id],
            warnings=warnings,
            notes=notes,
        )


def _find_codex_rollout(
    src_exec: HostExecutor, sessions_root: str, native_id: str
) -> Optional[tuple[str, str]]:
    if isinstance(src_exec, LocalExecutor):
        root_path = Path(sessions_root)
        if not root_path.is_dir():
            return None
        for candidate in sorted(root_path.rglob(f"*{native_id}*")):
            if candidate.is_file():
                rel = candidate.relative_to(root_path).as_posix()
                return str(candidate), rel
        return None
    res = src_exec.run(
        ["find", sessions_root, "-type", "f", "-name", f"*{native_id}*"],
        timeout=20,
    )
    if not res.ok:
        return None
    prefix = sessions_root.rstrip("/") + "/"
    for line in sorted(res.stdout_text.splitlines()):
        path = line.strip()
        if path.startswith(prefix):
            return path, path[len(prefix) :]
    return None


def _is_safe_rel_path(rel_path: str) -> bool:
    if not rel_path or rel_path.startswith("/"):
        return False
    parts = PurePosixPath(rel_path).parts
    return ".." not in parts and "." not in parts


class CodexAdapter(AgentAdapter):
    """Capture and restore Codex session rollouts under ~/.codex/sessions/."""

    name = "codex"

    def matches(self, pane: PaneInfo) -> bool:
        provider = (pane.provider or "").strip().lower()
        return provider == "codex" and bool(pane.native_id)

    def capture(
        self,
        pane: PaneInfo,
        src_exec: HostExecutor,
        staging_dir: Path,
        *,
        include_scrollback: bool = True,
    ) -> AgentBundle:
        del include_scrollback
        native_id = validate_native_id(pane.native_id or "")
        sessions_root = posixpath.join(src_exec.home_dir(), ".codex", "sessions")
        found = _find_codex_rollout(src_exec, sessions_root, native_id)
        if not found:
            msg = (
                f"Codex rollout matching {native_id} not found under "
                f"{sessions_root} on {src_exec.spec.name}"
            )
            return AgentBundle(
                adapter=self.name,
                provider="codex",
                native_id=native_id,
                src_cwd=pane.cwd,
                warnings=[msg],
                failed=True,
            )
        full_path, rel_path = found
        if not _is_safe_rel_path(rel_path):
            return AgentBundle(
                adapter=self.name,
                provider="codex",
                native_id=native_id,
                src_cwd=pane.cwd,
                warnings=[f"Refused unsafe Codex rollout relative path: {rel_path}"],
                failed=True,
            )
        raw = src_exec.read_file(full_path)
        staged = staging_dir / f"codex-{_safe_filename(native_id)}.jsonl"
        staged.write_bytes(raw)
        return AgentBundle(
            adapter=self.name,
            provider="codex",
            native_id=native_id,
            src_cwd=pane.cwd,
            payload_path=str(staged),
            metadata={"rel_path": rel_path, "source_file": full_path},
        )

    def restore(
        self,
        bundle: AgentBundle,
        mapped_cwd: str,
        dst_exec: HostExecutor,
        *,
        session_name: str = "session",
        pane_index: int = 0,
        same_host: bool = False,
        replace: bool = False,
    ) -> RestoreResult:
        del session_name, pane_index
        warnings = list(bundle.warnings)
        notes: list[str] = []
        rel_path = bundle.metadata.get("rel_path", "")
        if (
            bundle.failed
            or not bundle.payload_path
            or not bundle.native_id
            or not _is_safe_rel_path(rel_path)
        ):
            return RestoreResult(command=[], warnings=warnings, failed=True)
        native_id = validate_native_id(bundle.native_id)
        raw = Path(bundle.payload_path).read_bytes()
        rewritten = rewrite_codex_jsonl(raw, bundle.src_cwd, mapped_cwd)
        dest_file = posixpath.join(dst_exec.home_dir(), ".codex", "sessions", rel_path)
        _write_transcript_safe(
            dest_file,
            rewritten,
            bundle.metadata.get("source_file"),
            dst_exec,
            same_host=same_host,
            replace=replace,
            warnings=warnings,
            notes=notes,
        )
        return RestoreResult(
            command=["codex", "resume", native_id],
            warnings=warnings,
            notes=notes,
        )


class ShellAdapter(AgentAdapter):
    """Fallback adapter for plain shells and non-migratable terminal programs."""

    name = "shell"

    def matches(self, pane: PaneInfo) -> bool:
        return True

    def capture(
        self,
        pane: PaneInfo,
        src_exec: HostExecutor,
        staging_dir: Path,
        *,
        include_scrollback: bool = True,
    ) -> AgentBundle:
        warnings: list[str] = []
        metadata: dict[str, str] = {"program": pane.program or ""}
        prog_base = posixpath.basename((pane.program or "").strip()).lower()
        if prog_base and prog_base not in COMMON_SHELLS:
            metadata["non_shell"] = "1"
            warnings.append(
                f"Pane {pane.pane_id} was running '{pane.program}', which cannot be migrated live; starting a shell instead."
            )
        payload_path: Optional[str] = None
        if include_scrollback and pane.pane_id:
            snap = src_exec.run_phux(
                ["snapshot", "--scrollback=200", "--tail", "200", pane.pane_id],
                timeout=20,
            )
            if snap.ok and snap.stdout.strip():
                staged = staging_dir / f"scrollback-{_safe_filename(pane.pane_id)}.txt"
                staged.write_bytes(snap.stdout)
                payload_path = str(staged)
        return AgentBundle(
            adapter=self.name,
            provider=None,
            native_id=None,
            src_cwd=pane.cwd,
            payload_path=payload_path,
            metadata=metadata,
            warnings=warnings,
        )

    def restore(
        self,
        bundle: AgentBundle,
        mapped_cwd: str,
        dst_exec: HostExecutor,
        *,
        session_name: str = "session",
        pane_index: int = 0,
        same_host: bool = False,
        replace: bool = False,
    ) -> RestoreResult:
        del mapped_cwd, same_host, replace
        warnings = list(bundle.warnings)
        notes: list[str] = []
        if not bundle.payload_path:
            return RestoreResult(command=[], warnings=warnings, notes=notes)
        raw = Path(bundle.payload_path).read_bytes()
        safe_session = _safe_filename(session_name)
        remote_file = posixpath.join(
            dst_exec.state_home(),
            "phux",
            "teleport-scrollback",
            f"{safe_session}-{pane_index}.txt",
        )
        dst_exec.write_file(remote_file, raw, mode=0o600)
        notes.append(f"Saved scrollback to {remote_file}")
        quoted = shlex.quote(remote_file)
        launch = [
            "sh",
            "-c",
            f"cat -- {quoted}; printf '\\n--- teleported scrollback ({safe_session}) ---\\n'; exec \"${{SHELL:-/bin/sh}}\"",
        ]
        return RestoreResult(command=launch, warnings=warnings, notes=notes)


class AdapterRegistry:
    """Ordered registry of pane adapters, ending with the ShellAdapter fallback."""

    def __init__(self, adapters: Optional[list[AgentAdapter]] = None) -> None:
        self._adapters: list[AgentAdapter] = (
            list(adapters)
            if adapters is not None
            else [
                OpenCodeAdapter(),
                ClaudeCodeAdapter(),
                CodexAdapter(),
                ShellAdapter(),
            ]
        )

    def register(self, adapter: AgentAdapter, *, before_fallback: bool = True) -> None:
        """Register a custom adapter, by default before the ShellAdapter fallback."""
        if before_fallback and self._adapters and isinstance(self._adapters[-1], ShellAdapter):
            self._adapters.insert(len(self._adapters) - 1, adapter)
        else:
            self._adapters.append(adapter)

    def match(self, pane: PaneInfo) -> AgentAdapter:
        """Return the first adapter matching `pane`."""
        for adapter in self._adapters:
            if adapter.matches(pane):
                return adapter
        return ShellAdapter()


# ---------------------------------------------------------------------------
# Git repository synchronization
# ---------------------------------------------------------------------------

_SCP_REMOTE_RE = re.compile(r"^(?:(?P<user>[^@:/]+)@)?(?P<host>[^:/]+):(?P<path>.+)$")


def normalize_git_url(url: str) -> str:
    """Normalize git remote URLs so SSH and HTTPS forms of the same repo compare equal."""
    raw = url.strip()
    if not raw:
        return ""
    if "://" in raw:
        parsed = urlparse(raw)
        scheme = parsed.scheme.lower()
        if scheme == "file":
            path = parsed.path
            return _trim_git_suffix(path)
        host = (parsed.hostname or "").lower()
        port = parsed.port
        default_ports = {"ssh": 22, "git+ssh": 22, "http": 80, "https": 443, "git": 9418}
        host_part = host if (port is None or default_ports.get(scheme) == port) else f"{host}:{port}"
        path = parsed.path.lstrip("/")
        return _trim_git_suffix(f"{host_part}/{path}")
    scp_match = _SCP_REMOTE_RE.match(raw)
    if scp_match and not raw.startswith("/"):
        host = scp_match.group("host").lower()
        path = scp_match.group("path").lstrip("/")
        return _trim_git_suffix(f"{host}/{path}")
    return _trim_git_suffix(raw)


def _trim_git_suffix(value: str) -> str:
    cleaned = value.rstrip("/")
    if cleaned.endswith(".git"):
        cleaned = cleaned[:-4]
    return cleaned.rstrip("/")


def sanitize_branch_name(branch: str) -> str:
    cleaned = re.sub(r"[^A-Za-z0-9._-]+", "-", branch).strip("-.")
    return cleaned[:48] or "detached"


def _validate_tar_member(member: tarfile.TarInfo) -> None:
    name = member.name
    if not name or name.startswith("/") or "\x00" in name:
        raise ValueError(f"unsafe tar member path: {name!r}")
    if ".." in PurePosixPath(name).parts:
        raise ValueError(f"path traversal in tar member: {name!r}")
    if member.isdev() or member.isfifo():
        raise ValueError(f"unsupported special file in tar: {name!r}")
    if member.issym() or member.islnk():
        link = member.linkname
        if not link or link.startswith("/") or ".." in PurePosixPath(link).parts:
            raise ValueError(f"unsafe link target in tar: {name!r} -> {link!r}")


def validate_tar_bytes(tar_bytes: bytes) -> list[str]:
    """Validate that a tar archive contains no path traversal or unsafe entries."""
    names: list[str] = []
    with tarfile.open(fileobj=io.BytesIO(tar_bytes), mode="r:*") as tf:
        for member in tf.getmembers():
            _validate_tar_member(member)
            names.append(member.name)
    return names


def safe_extract_tar(tar_bytes: bytes, dest_dir: Path) -> list[str]:
    """Validate and safely extract a tar archive into `dest_dir`."""
    names = validate_tar_bytes(tar_bytes)
    root = dest_dir.resolve()
    with tarfile.open(fileobj=io.BytesIO(tar_bytes), mode="r:*") as tf:
        for member in tf.getmembers():
            target = (root / member.name).resolve()
            if target != root and root not in target.parents:
                raise ValueError(f"tar member escapes destination: {member.name!r}")
        tf.extractall(path=root)
    return names


def _pack_files_local(root_dir: Path, rel_paths: list[str]) -> bytes:
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w") as tf:
        for rel in rel_paths:
            full = root_dir / rel
            if full.exists() or full.is_symlink():
                tf.add(full, arcname=rel, recursive=False)
    return buf.getvalue()


@dataclass
class GitSnapshot:
    """Captured metadata and dirty state of a source git repository."""

    root: str
    repo_name: str
    remote_url: Optional[str]
    normalized_remote: Optional[str]
    branch: Optional[str]
    head_sha: str
    is_dirty: bool
    patch_bytes: bytes = b""
    untracked_files: list[str] = field(default_factory=list)
    included_extra_files: list[str] = field(default_factory=list)
    skipped_ignored_files: list[str] = field(default_factory=list)


def _validate_git_url(url: str) -> str:
    """Reject option-like or control-character-bearing git remote URLs."""
    cleaned = url.strip()
    if not cleaned:
        raise ValueError("git remote URL must not be empty")
    if cleaned.startswith("-"):
        raise ValueError(f"git remote URL must not start with '-': {redact_git_url(cleaned)!r}")
    if _GIT_URL_BAD_CHARS_RE.search(cleaned):
        raise ValueError("git remote URL must not contain control characters")
    return cleaned


def redact_git_url(url: str) -> str:
    """Redact embedded credentials (user:pass@ or token@) from a git URL for logging."""
    raw = url.strip()
    if "://" not in raw:
        return raw
    parsed = urlparse(raw)
    if parsed.username is None and parsed.password is None:
        return raw
    host = parsed.hostname or ""
    if ":" in host and not host.startswith("["):
        host = f"[{host}]"
    port = f":{parsed.port}" if parsed.port is not None else ""
    redacted_netloc = f"***@{host}{port}"
    return urlunparse(parsed._replace(netloc=redacted_netloc))


@dataclass
class GitSyncResult:
    """Result of synchronizing a git repository to a target host."""

    source_root: str
    target_root: str
    branch: Optional[str]
    head_sha: str
    created_worktree: bool = False
    cloned: bool = False
    applied_patch: bool = False
    untracked_count: int = 0
    warnings: list[str] = field(default_factory=list)
    had_error: bool = False


def _split_nul_paths(raw: bytes) -> list[str]:
    if not raw:
        return []
    return [chunk.decode("utf-8", errors="replace") for chunk in raw.split(b"\x00") if chunk]


def _matches_any_glob(rel_path: str, globs: list[str]) -> bool:
    base = posixpath.basename(rel_path)
    for pattern in globs:
        if fnmatch.fnmatch(rel_path, pattern) or fnmatch.fnmatch(base, pattern):
            return True
    return False


def _list_git_files(src_exec: HostExecutor, root: str, extra_args: list[str]) -> list[str]:
    res = src_exec.run(["git", "ls-files", *extra_args, "-z"], cwd=root, timeout=30)
    return _split_nul_paths(res.stdout) if res.ok else []


def _partition_ignored_files(
    ignored: list[str], include_globs: Optional[list[str]]
) -> tuple[list[str], list[str]]:
    globs = [g.strip() for g in (include_globs or []) if g.strip()]
    included = [p for p in ignored if globs and _matches_any_glob(p, globs)]
    included_set = set(included)
    skipped = [
        p
        for p in ignored
        if p not in included_set and _matches_any_glob(p, list(NOTABLE_IGNORED_PATTERNS))
    ][:10]
    return included, skipped


class GitSync:
    """Inspect source git repos and safely synchronize them onto target hosts."""

    def inspect_repo(
        self,
        cwd: str,
        src_exec: HostExecutor,
        include_globs: Optional[list[str]] = None,
    ) -> Optional[GitSnapshot]:
        """Inspect the git repository containing `cwd`, or return None if not in git."""
        top = src_exec.run(["git", "rev-parse", "--show-toplevel"], cwd=cwd, timeout=20)
        if not top.ok or not top.stdout_text.strip():
            return None
        root = top.stdout_text.strip()
        head_res = src_exec.run(["git", "rev-parse", "HEAD"], cwd=root, timeout=20)
        head_sha = head_res.stdout_text.strip() if head_res.ok else ""
        branch_res = src_exec.run(
            ["git", "symbolic-ref", "--quiet", "--short", "HEAD"], cwd=root, timeout=20
        )
        branch = branch_res.stdout_text.strip() if branch_res.ok else None
        remote_res = src_exec.run(["git", "remote", "get-url", "origin"], cwd=root, timeout=20)
        remote_url = remote_res.stdout_text.strip() if remote_res.ok else None

        diff_flags = [
            "--no-ext-diff",
            "--no-textconv",
            "--src-prefix=a/",
            "--dst-prefix=b/",
        ]
        diff_cmd = (
            ["git", "diff", *diff_flags, "HEAD", "--binary"]
            if head_sha
            else ["git", "diff", *diff_flags, "--cached", "--binary"]
        )
        diff_res = src_exec.run(diff_cmd, cwd=root, timeout=45)
        if not diff_res.ok:
            raise RuntimeError(
                f"git diff failed in {root} (exit {diff_res.code}): "
                f"{diff_res.stderr_text.strip() or 'command failed'}"
            )
        patch_bytes = diff_res.stdout

        untracked = _list_git_files(src_exec, root, ["--others", "--exclude-standard"])
        ignored = _list_git_files(src_exec, root, ["--others", "--ignored", "--exclude-standard"])
        included_extra, skipped_notable = _partition_ignored_files(ignored, include_globs)

        return GitSnapshot(
            root=root,
            repo_name=posixpath.basename(root.rstrip("/")) or "repo",
            remote_url=remote_url,
            normalized_remote=normalize_git_url(remote_url) if remote_url else None,
            branch=branch,
            head_sha=head_sha,
            is_dirty=bool(patch_bytes or untracked),
            patch_bytes=patch_bytes,
            untracked_files=untracked,
            included_extra_files=included_extra,
            skipped_ignored_files=skipped_notable,
        )

    def default_workspace_roots(
        self, dst_exec: HostExecutor, explicit_root: Optional[str] = None
    ) -> list[str]:
        """Return ordered candidate workspace roots on the target host."""
        home = dst_exec.home_dir()
        raw_roots: list[str] = []
        for candidate in (
            explicit_root,
            os.environ.get("TELEPORT_DIR"),
            os.environ.get("TELEPORT_WORKSPACE_ROOT"),
        ):
            if candidate:
                raw_roots.append(self._expand_remote_tilde(candidate, home))
        for sub in DEFAULT_WORKSPACE_SUBDIRS:
            raw_roots.append(posixpath.join(home, sub))
        seen: set[str] = set()
        unique: list[str] = []
        for root in raw_roots:
            norm = posixpath.normpath(root)
            if norm not in seen:
                seen.add(norm)
                unique.append(norm)
        return unique

    @staticmethod
    def _expand_remote_tilde(path: str, home: str) -> str:
        if path == "~":
            return home
        if path.startswith("~/"):
            return posixpath.join(home, path[2:])
        return path

    def _repo_matches_remote(
        self, repo_path: str, norm_remote: Optional[str], dst_exec: HostExecutor
    ) -> bool:
        if not dst_exec.exists(repo_path):
            return False
        top = dst_exec.run(["git", "rev-parse", "--show-toplevel"], cwd=repo_path, timeout=15)
        if not top.ok:
            return False
        if not norm_remote:
            return True
        rem = dst_exec.run(["git", "remote", "get-url", "origin"], cwd=repo_path, timeout=15)
        if not rem.ok:
            return False
        return normalize_git_url(rem.stdout_text) == norm_remote

    def _scan_local_for_remote(
        self, workspace_roots: list[str], norm_remote: str, dst_exec: HostExecutor
    ) -> Optional[str]:
        visited: set[str] = set()
        for ws_root in workspace_roots:
            root_path = Path(ws_root)
            if not root_path.is_dir():
                continue
            for dirpath, dirnames, filenames in os.walk(root_path):
                rel = os.path.relpath(dirpath, root_path)
                depth = 0 if rel == "." else rel.count(os.sep) + 1
                if ".git" in dirnames or ".git" in filenames:
                    dirnames[:] = []
                    if dirpath not in visited:
                        visited.add(dirpath)
                        if self._repo_matches_remote(dirpath, norm_remote, dst_exec):
                            return dirpath
                    continue
                if depth >= 3:
                    dirnames[:] = []
                else:
                    dirnames[:] = [
                        d
                        for d in dirnames
                        if not d.startswith(".") and d not in _SKIP_SCAN_DIRS
                    ]
        return None

    def _scan_remote_for_remote(
        self, workspace_roots: list[str], norm_remote: str, dst_exec: HostExecutor
    ) -> Optional[str]:
        quoted_roots = " ".join(shlex.quote(r) for r in workspace_roots)
        script = (
            f"for base in {quoted_roots}; do "
            '[ -d "$base" ] || continue; '
            'find "$base" -maxdepth 4 '
            "\\( -name .teleport-worktrees -o -name node_modules -o -name target "
            "-o -name .cache -o -name .local -o -name .venv \\) -prune "
            "-o -name .git -print -prune 2>/dev/null | while IFS= read -r g; do "
            'd=$(dirname "$g"); '
            'u=$(git -C "$d" remote get-url origin 2>/dev/null || true); '
            '[ -n "$u" ] && printf \'%s\\t%s\\n\' "$d" "$u"; '
            "done; done"
        )
        res = dst_exec.run(["sh", "-c", script], timeout=30)
        if not res.ok:
            return None
        for line in res.stdout_text.splitlines():
            if "\t" not in line:
                continue
            repo_dir, url = line.split("\t", 1)
            if normalize_git_url(url) == norm_remote:
                return repo_dir
        return None

    def find_target_repo(
        self,
        snapshot: GitSnapshot,
        src_host: str,
        dst_exec: HostExecutor,
        workspace_roots: list[str],
        path_map: PathMapStore,
    ) -> Optional[str]:
        """Locate an existing checkout of `snapshot` on the target host."""
        dst_host = dst_exec.spec.name
        cached_path = path_map.get_path(src_host, snapshot.root, dst_host)
        if cached_path and self._repo_matches_remote(
            cached_path, snapshot.normalized_remote, dst_exec
        ):
            return cached_path
        if snapshot.normalized_remote:
            cached_remote = path_map.get_remote(dst_host, snapshot.normalized_remote)
            if cached_remote and self._repo_matches_remote(
                cached_remote, snapshot.normalized_remote, dst_exec
            ):
                return cached_remote
            if isinstance(dst_exec, LocalExecutor):
                return self._scan_local_for_remote(
                    workspace_roots, snapshot.normalized_remote, dst_exec
                )
            return self._scan_remote_for_remote(
                workspace_roots, snapshot.normalized_remote, dst_exec
            )
        return None

    def _create_source_bundle(self, snapshot: GitSnapshot, src_exec: HostExecutor) -> bytes:
        if not snapshot.head_sha:
            return b""
        if isinstance(src_exec, LocalExecutor):
            tmp_dir = tempfile.mkdtemp(prefix="phux-teleport-bundle-")
            os.chmod(tmp_dir, 0o700)
            tmp_bundle = posixpath.join(tmp_dir, "repo.bundle")
            try:
                res = src_exec.run(
                    ["git", "bundle", "create", "--", tmp_bundle, "HEAD"],
                    cwd=snapshot.root,
                    timeout=60,
                )
                if not res.ok:
                    raise RuntimeError(
                        f"git bundle create failed for {snapshot.root}: {res.stderr_text.strip()}"
                    )
                return src_exec.read_file(tmp_bundle)
            finally:
                shutil.rmtree(tmp_dir, ignore_errors=True)

        mk = src_exec.run(
            [
                "sh",
                "-c",
                'd=$(mktemp -d "${TMPDIR:-/tmp}/phux-teleport-bundle.XXXXXX") && chmod 700 "$d" && printf "%s" "$d"',
            ],
            timeout=15,
        )
        if not mk.ok or not mk.stdout_text.strip():
            raise RuntimeError(
                f"failed to create 0700 temp dir for git bundle on {src_exec.spec.name}: "
                f"{mk.stderr_text.strip() or f'exit {mk.code}'}"
            )
        tmp_dir = mk.stdout_text.strip()
        tmp_bundle = posixpath.join(tmp_dir, "repo.bundle")
        try:
            res = src_exec.run(
                ["git", "bundle", "create", "--", tmp_bundle, "HEAD"],
                cwd=snapshot.root,
                timeout=60,
            )
            if not res.ok:
                raise RuntimeError(
                    f"git bundle create failed for {snapshot.root}: {res.stderr_text.strip()}"
                )
            return src_exec.read_file(tmp_bundle)
        finally:
            src_exec.run(["rm", "-rf", "--", tmp_dir], timeout=15)

    def _fetch_bundle(
        self, repo_dir: str, bundle_bytes: bytes, dst_exec: HostExecutor
    ) -> None:
        if not bundle_bytes:
            return
        tmp_bundle = posixpath.join(
            dst_exec.home_dir(),
            ".cache",
            "phux-teleport",
            f"repo-{uuid.uuid4().hex[:12]}.bundle",
        )
        try:
            dst_exec.write_file(tmp_bundle, bundle_bytes, mode=0o600)
            res = dst_exec.run(
                ["git", "fetch", "--", tmp_bundle, "HEAD"], cwd=repo_dir, timeout=60
            )
            if not res.ok:
                raise RuntimeError(
                    f"git fetch from bundle failed in {repo_dir}: {res.stderr_text.strip()}"
                )
        finally:
            dst_exec.run(["rm", "-f", "--", tmp_bundle], timeout=15)

    def _ensure_commit_present(
        self,
        repo_dir: str,
        snapshot: GitSnapshot,
        src_exec: HostExecutor,
        dst_exec: HostExecutor,
        bundle_cache: list[Optional[bytes]],
    ) -> None:
        if not snapshot.head_sha:
            return
        have = dst_exec.run(
            ["git", "cat-file", "-e", f"{snapshot.head_sha}^{{commit}}"],
            cwd=repo_dir,
            timeout=15,
        )
        if have.ok:
            return
        if snapshot.remote_url:
            dst_exec.run(["git", "fetch", "origin"], cwd=repo_dir, timeout=60)
            have = dst_exec.run(
                ["git", "cat-file", "-e", f"{snapshot.head_sha}^{{commit}}"],
                cwd=repo_dir,
                timeout=15,
            )
            if have.ok:
                return
        if bundle_cache[0] is None:
            bundle_cache[0] = self._create_source_bundle(snapshot, src_exec)
        self._fetch_bundle(repo_dir, bundle_cache[0], dst_exec)

    def _pick_worktree_dir(
        self, existing_root: str, snapshot: GitSnapshot, dst_exec: HostExecutor
    ) -> str:
        parent = posixpath.dirname(existing_root.rstrip("/")) or "/"
        wt_base = posixpath.join(parent, ".teleport-worktrees")
        short_sha = (snapshot.head_sha or "unborn")[:8]
        branch_part = sanitize_branch_name(snapshot.branch or "detached")
        base_name = f"{snapshot.repo_name}-{branch_part}-{short_sha}"
        candidate = posixpath.join(wt_base, base_name)
        idx = 2
        while dst_exec.exists(candidate):
            candidate = posixpath.join(wt_base, f"{base_name}-{idx}")
            idx += 1
        return candidate

    def _create_sibling_worktree(
        self,
        existing_root: str,
        snapshot: GitSnapshot,
        dst_exec: HostExecutor,
        warnings: list[str],
    ) -> str:
        wt_dir = self._pick_worktree_dir(existing_root, snapshot, dst_exec)
        dst_exec.mkdir_p(posixpath.dirname(wt_dir))
        branch = snapshot.branch
        use_branch = False
        if branch:
            ref_check = dst_exec.run(
                ["git", "show-ref", "--verify", "--quiet", f"refs/heads/{branch}"],
                cwd=existing_root,
                timeout=15,
            )
            use_branch = not ref_check.ok
        if use_branch and branch:
            cmd = ["git", "worktree", "add", "-b", branch, "--", wt_dir, snapshot.head_sha]
        else:
            cmd = ["git", "worktree", "add", "--detach", "--", wt_dir, snapshot.head_sha]
        res = dst_exec.run(cmd, cwd=existing_root, timeout=60)
        if not res.ok:
            raise RuntimeError(
                f"git worktree add failed at {wt_dir}: {res.stderr_text.strip()}"
            )
        if branch and not use_branch:
            warnings.append(
                f"Created detached worktree {wt_dir} because branch '{branch}' already exists in {existing_root}."
            )
        return wt_dir

    def _existing_repo_status(
        self, existing_root: str, dst_exec: HostExecutor
    ) -> tuple[bool, Optional[str]]:
        status = dst_exec.run(
            ["git", "status", "--porcelain", "--untracked-files=all"],
            cwd=existing_root,
            timeout=20,
        )
        is_clean = status.ok and not status.stdout_text.strip()
        branch_res = dst_exec.run(
            ["git", "symbolic-ref", "--quiet", "--short", "HEAD"],
            cwd=existing_root,
            timeout=15,
        )
        cur_branch = branch_res.stdout_text.strip() if branch_res.ok else None
        return is_clean, cur_branch

    @staticmethod
    def _find_conflicting_extra_files(
        target_root: str, snapshot: GitSnapshot, dst_exec: HostExecutor
    ) -> list[str]:
        extra = list(dict.fromkeys([*snapshot.untracked_files, *snapshot.included_extra_files]))
        conflicts: list[str] = []
        for rel in extra:
            if dst_exec.exists(posixpath.join(target_root, rel)):
                conflicts.append(rel)
        return conflicts

    def _try_fast_forward(
        self, existing_root: str, head_sha: str, dst_exec: HostExecutor
    ) -> bool:
        cur_head = dst_exec.run(["git", "rev-parse", "HEAD"], cwd=existing_root, timeout=15)
        if cur_head.ok and cur_head.stdout_text.strip() == head_sha:
            return True
        anc = dst_exec.run(
            ["git", "merge-base", "--is-ancestor", "HEAD", head_sha],
            cwd=existing_root,
            timeout=15,
        )
        if not anc.ok:
            return False
        ff = dst_exec.run(
            ["git", "merge", "--ff-only", head_sha], cwd=existing_root, timeout=30
        )
        return ff.ok

    def _sync_existing_repo(
        self,
        existing_root: str,
        snapshot: GitSnapshot,
        src_exec: HostExecutor,
        dst_exec: HostExecutor,
        bundle_cache: list[Optional[bytes]],
        warnings: list[str],
        *,
        dry_run: bool,
    ) -> tuple[str, bool]:
        is_clean, cur_branch = self._existing_repo_status(existing_root, dst_exec)
        same_branch = bool(snapshot.branch) and cur_branch == snapshot.branch
        conflicts = self._find_conflicting_extra_files(existing_root, snapshot, dst_exec)

        if dry_run:
            if is_clean and same_branch and not conflicts:
                return existing_root, False
            return self._pick_worktree_dir(existing_root, snapshot, dst_exec), True

        self._ensure_commit_present(existing_root, snapshot, src_exec, dst_exec, bundle_cache)

        if is_clean and same_branch and not conflicts and snapshot.head_sha:
            if self._try_fast_forward(existing_root, snapshot.head_sha, dst_exec):
                return existing_root, False
            warnings.append(
                f"Target checkout {existing_root} has diverged commits; preserving it and creating a sibling worktree."
            )
        else:
            if conflicts:
                listed = ", ".join(conflicts[:5])
                reason = f"already has local file(s) ({listed})"
            elif not is_clean:
                reason = "has uncommitted changes"
            else:
                reason = f"is on branch '{cur_branch or 'detached'}'"
            warnings.append(
                f"Target checkout {existing_root} {reason}; creating a sibling worktree to avoid clobbering."
            )

        wt_dir = self._create_sibling_worktree(existing_root, snapshot, dst_exec, warnings)
        return wt_dir, True

    def _choose_clone_dest(
        self, snapshot: GitSnapshot, workspace_roots: list[str], dst_exec: HostExecutor
    ) -> str:
        base = workspace_roots[0]
        for candidate in workspace_roots:
            if dst_exec.exists(candidate):
                base = candidate
                break
        dest = posixpath.join(base, snapshot.repo_name)
        idx = 2
        while dst_exec.exists(dest):
            dest = posixpath.join(base, f"{snapshot.repo_name}-{idx}")
            idx += 1
        return dest

    def _clone_fresh_repo(
        self,
        snapshot: GitSnapshot,
        src_exec: HostExecutor,
        dst_exec: HostExecutor,
        workspace_roots: list[str],
        bundle_cache: list[Optional[bytes]],
        *,
        dry_run: bool,
    ) -> str:
        dest = self._choose_clone_dest(snapshot, workspace_roots, dst_exec)
        if dry_run:
            return dest
        dst_exec.mkdir_p(posixpath.dirname(dest))
        cloned = False
        safe_remote = _validate_git_url(snapshot.remote_url) if snapshot.remote_url else None
        if safe_remote:
            clone_res = dst_exec.run(
                ["git", "clone", "--", safe_remote, dest], timeout=120
            )
            cloned = clone_res.ok
        if not cloned:
            init_res = dst_exec.run(["git", "init", dest], timeout=30)
            if not init_res.ok:
                raise RuntimeError(
                    f"git init failed at {dest}: {init_res.stderr_text.strip()}"
                )
            if safe_remote:
                dst_exec.run(
                    ["git", "remote", "add", "--", "origin", safe_remote],
                    cwd=dest,
                    timeout=15,
                )
        self._ensure_commit_present(dest, snapshot, src_exec, dst_exec, bundle_cache)
        if snapshot.head_sha:
            if snapshot.branch:
                co = dst_exec.run(
                    ["git", "checkout", "-B", snapshot.branch, snapshot.head_sha],
                    cwd=dest,
                    timeout=30,
                )
            else:
                co = dst_exec.run(
                    ["git", "checkout", "--detach", snapshot.head_sha],
                    cwd=dest,
                    timeout=30,
                )
            if not co.ok:
                raise RuntimeError(
                    f"git checkout failed at {dest}: {co.stderr_text.strip()}"
                )
        return dest

    def _transfer_extra_files(
        self,
        snapshot: GitSnapshot,
        target_root: str,
        src_exec: HostExecutor,
        dst_exec: HostExecutor,
        warnings: list[str],
    ) -> tuple[int, bool]:
        all_files = list(dict.fromkeys([*snapshot.untracked_files, *snapshot.included_extra_files]))
        if not all_files:
            return 0, False
        files: list[str] = []
        for rel in all_files:
            if dst_exec.exists(posixpath.join(target_root, rel)):
                warnings.append(
                    f"Skipped copying '{rel}' into {target_root}: file already exists on target."
                )
                continue
            files.append(rel)
        if not files:
            return 0, False
        count = 0
        had_error = False
        batch_size = 100
        for start in range(0, len(files), batch_size):
            batch = files[start : start + batch_size]
            if isinstance(src_exec, LocalExecutor):
                tar_bytes = _pack_files_local(Path(snapshot.root), batch)
            else:
                pack = src_exec.run(
                    ["tar", "-cf", "-", "--", *batch], cwd=snapshot.root, timeout=60
                )
                if not pack.ok:
                    had_error = True
                    warnings.append(
                        f"Failed to pack untracked files from {snapshot.root}: {pack.stderr_text.strip()}"
                    )
                    continue
                tar_bytes = pack.stdout
            names = validate_tar_bytes(tar_bytes)
            if isinstance(dst_exec, LocalExecutor):
                safe_extract_tar(tar_bytes, Path(target_root))
            else:
                unpack = dst_exec.run(
                    ["tar", "-xf", "-"],
                    cwd=target_root,
                    stdin_bytes=tar_bytes,
                    timeout=60,
                )
                if not unpack.ok:
                    had_error = True
                    warnings.append(
                        f"Failed to unpack untracked files into {target_root}: {unpack.stderr_text.strip()}"
                    )
                    continue
            count += len(names)
        return count, had_error

    def sync_repo(
        self,
        snapshot: GitSnapshot,
        src_exec: HostExecutor,
        dst_exec: HostExecutor,
        workspace_roots: list[str],
        path_map: PathMapStore,
        include_globs: Optional[list[str]] = None,
        *,
        dry_run: bool = False,
    ) -> GitSyncResult:
        """Synchronize `snapshot` (commits, dirty diff, untracked files) to target host."""
        del include_globs  # already incorporated into snapshot.included_extra_files
        warnings: list[str] = []
        bundle_cache: list[Optional[bytes]] = [None]
        existing = self.find_target_repo(
            snapshot, src_exec.spec.name, dst_exec, workspace_roots, path_map
        )

        created_worktree = False
        cloned = False
        if existing:
            target_root, created_worktree = self._sync_existing_repo(
                existing,
                snapshot,
                src_exec,
                dst_exec,
                bundle_cache,
                warnings,
                dry_run=dry_run,
            )
        else:
            target_root = self._clone_fresh_repo(
                snapshot,
                src_exec,
                dst_exec,
                workspace_roots,
                bundle_cache,
                dry_run=dry_run,
            )
            cloned = True

        applied_patch = False
        untracked_count = 0
        had_error = False
        if not dry_run:
            if snapshot.patch_bytes:
                apply_res = dst_exec.run(
                    ["git", "apply", "--binary"],
                    cwd=target_root,
                    stdin_bytes=snapshot.patch_bytes,
                    timeout=45,
                )
                if not apply_res.ok:
                    apply_res = dst_exec.run(
                        ["git", "apply", "--binary", "--3way"],
                        cwd=target_root,
                        stdin_bytes=snapshot.patch_bytes,
                        timeout=45,
                    )
                if apply_res.ok:
                    applied_patch = True
                else:
                    had_error = True
                    warnings.append(
                        f"git apply failed in {target_root}: {apply_res.stderr_text.strip()}"
                    )
            untracked_count, extra_err = self._transfer_extra_files(
                snapshot, target_root, src_exec, dst_exec, warnings
            )
            if extra_err:
                had_error = True
            if not created_worktree:
                path_map.set_path(
                    src_exec.spec.name, snapshot.root, dst_exec.spec.name, target_root
                )
                if snapshot.normalized_remote:
                    path_map.set_remote(
                        dst_exec.spec.name, snapshot.normalized_remote, target_root
                    )
                path_map.save()
        else:
            applied_patch = bool(snapshot.patch_bytes)
            untracked_count = len(snapshot.untracked_files) + len(
                snapshot.included_extra_files
            )

        if snapshot.skipped_ignored_files:
            names = ", ".join(snapshot.skipped_ignored_files)
            warnings.append(
                f"Skipped gitignored files in {snapshot.repo_name} (pass --include or TELEPORT_INCLUDE to copy): {names}"
            )

        return GitSyncResult(
            source_root=snapshot.root,
            target_root=target_root,
            branch=snapshot.branch,
            head_sha=snapshot.head_sha,
            created_worktree=created_worktree,
            cloned=cloned,
            applied_patch=applied_patch,
            untracked_count=untracked_count,
            warnings=warnings,
            had_error=had_error,
        )
