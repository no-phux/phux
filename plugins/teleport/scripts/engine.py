"""Core teleportation pipeline: inspect, guard, sync git, migrate agents, recreate session."""

from __future__ import annotations

from dataclasses import asdict, dataclass, field
import json
import os
from pathlib import Path
import posixpath
import tempfile
from typing import Callable, Optional
import uuid

from adapters import (
    AdapterRegistry,
    GitSnapshot,
    GitSync,
    GitSyncResult,
    PaneInfo,
)
from hosts import (
    HostExecutor,
    HostSpec,
    PathMapStore,
    discover_hosts,
    host_identity,
    make_executor,
    resolve_host,
)

ProgressFn = Callable[[str], None]
ExecutorFactory = Callable[[HostSpec], HostExecutor]
_DEFAULT_PANE_TITLES = frozenset({"", "shell"})


class TeleportError(RuntimeError):
    """Recoverable error raised when a teleport operation cannot proceed."""


class TeleportBusyError(TeleportError):
    """Raised when one or more panes in the source session are actively working."""

    def __init__(self, busy_panes: list[PaneInfo]) -> None:
        self.busy_panes = busy_panes
        names = ", ".join(
            f"{p.pane_id} ({p.title or p.provider or p.program or 'agent'})"
            for p in busy_panes
        )
        super().__init__(
            f"Refusing to teleport while agent pane(s) are working: {names}. "
            "Wait for them to finish or re-run with --force."
        )


@dataclass
class TeleportRequest:
    """Parameters governing a session teleport operation."""

    session: str
    source_host: str = ""
    source_local: bool = True
    target_host: str = ""
    target_local: bool = False
    target_session: Optional[str] = None
    move: bool = False
    force: bool = False
    dry_run: bool = False
    include_globs: list[str] = field(default_factory=list)
    include_scrollback: bool = True
    workspace_root: Optional[str] = None
    replace: bool = False


@dataclass
class PaneTransfer:
    """Per-pane plan or transfer outcome."""

    source_pane: str
    tab_id: str
    title: str
    source_cwd: str
    target_cwd: str
    adapter: str
    provider: Optional[str] = None
    native_id: Optional[str] = None
    command: list[str] = field(default_factory=list)
    target_pane: Optional[str] = None
    warnings: list[str] = field(default_factory=list)
    notes: list[str] = field(default_factory=list)
    failed: bool = False
    non_shell_fallback: bool = False


@dataclass
class TeleportPlan:
    """Dry-run plan produced without mutating the target host."""

    source_host: str
    target_host: str
    source_session: str
    target_session: str
    move: bool
    panes: list[PaneTransfer] = field(default_factory=list)
    repos: list[GitSyncResult] = field(default_factory=list)
    warnings: list[str] = field(default_factory=list)

    def to_dict(self) -> dict:
        return {
            "ok": True,
            "dry_run": True,
            "source_host": self.source_host,
            "target_host": self.target_host,
            "source_session": self.source_session,
            "target_session": self.target_session,
            "move": self.move,
            "panes": [asdict(p) for p in self.panes],
            "repos": [asdict(r) for r in self.repos],
            "warnings": list(self.warnings),
            "summary": self.summary(),
        }

    def summary(self) -> str:
        verb = "Would move" if self.move else "Would teleport"
        return (
            f"{verb} '{self.source_session}' ({len(self.panes)} pane(s), "
            f"{len(self.repos)} repo(s)) from {self.source_host} to "
            f"{self.target_host} as '{self.target_session}'."
        )


@dataclass
class TeleportResult:
    """Completed teleport outcome."""

    ok: bool
    source_host: str
    target_host: str
    source_session: str
    target_session: str
    dry_run: bool = False
    moved: bool = False
    panes: list[PaneTransfer] = field(default_factory=list)
    repos: list[GitSyncResult] = field(default_factory=list)
    warnings: list[str] = field(default_factory=list)

    def to_dict(self) -> dict:
        return {
            "ok": self.ok,
            "dry_run": self.dry_run,
            "moved": self.moved,
            "source_host": self.source_host,
            "target_host": self.target_host,
            "source_session": self.source_session,
            "target_session": self.target_session,
            "panes": [asdict(p) for p in self.panes],
            "repos": [asdict(r) for r in self.repos],
            "warnings": list(self.warnings),
            "summary": self.summary(),
        }

    def summary(self) -> str:
        if self.dry_run:
            return (
                f"Dry run: '{self.source_session}' ({len(self.panes)} pane(s), "
                f"{len(self.repos)} repo(s)) {self.source_host} -> {self.target_host} "
                f"as '{self.target_session}'."
            )
        verb = "Moved" if self.moved else "Teleported"
        warn_suffix = (
            f" ({len(self.warnings)} warning(s))" if self.warnings else ""
        )
        return (
            f"{verb} '{self.source_session}' -> {self.target_host}:'{self.target_session}' "
            f"({len(self.panes)} pane(s), {len(self.repos)} repo(s)){warn_suffix}."
        )


def choose_session_name(desired: str, existing: set[str]) -> str:
    """Return `desired` if unused on target, otherwise disambiguate cleanly."""
    if desired not in existing:
        return desired
    candidate = f"{desired}-teleported"
    if candidate not in existing:
        return candidate
    idx = 2
    while f"{desired}-{idx}" in existing:
        idx += 1
    return f"{desired}-{idx}"


def _normalize_state(raw: Optional[str]) -> str:
    value = (raw or "").strip().lower()
    if value == "needs_you":
        return "blocked"
    if value in ("working", "idle", "done", "blocked"):
        return value
    return "unknown"


def _parse_opened_pane_id(stdout_text: str) -> str:
    data = json.loads(stdout_text)
    block = data.get("block")
    if isinstance(block, dict) and isinstance(block.get("at"), str) and block["at"]:
        return block["at"]
    term_id = data.get("terminal_id")
    if isinstance(term_id, int):
        return f"@{term_id}"
    for key in ("pane", "terminal", "id"):
        val = data.get(key)
        if isinstance(val, str) and val:
            return val
    raise TeleportError(f"Could not determine created pane ID from phux output: {stdout_text!r}")


def _parse_agent_index(agent_payload: dict) -> dict[str, dict]:
    index: dict[str, dict] = {}
    agents = agent_payload.get("agents")
    if not isinstance(agents, list):
        return index
    for item in agents:
        if not isinstance(item, dict):
            continue
        term = item.get("terminal")
        if isinstance(term, str) and term:
            index[term] = item
    return index


def _extract_agent_identity(report: dict) -> tuple[Optional[str], Optional[str]]:
    provider: Optional[str] = None
    native_id: Optional[str] = None
    session_obj = report.get("agent_session")
    if isinstance(session_obj, dict):
        raw_provider = session_obj.get("provider")
        raw_native = session_obj.get("native_id")
        if isinstance(raw_provider, str) and raw_provider:
            provider = raw_provider
        if isinstance(raw_native, str) and raw_native:
            native_id = raw_native
    if not provider:
        ident = report.get("agent")
        if isinstance(ident, dict) and isinstance(ident.get("id"), str):
            agent_id = ident["id"]
            if agent_id not in ("", "unknown"):
                provider = agent_id
    return provider, native_id


def _merge_agent_metadata(pane: PaneInfo, report: Optional[dict]) -> None:
    if not report:
        return
    report_state = _normalize_state(report.get("state"))
    if report_state != "unknown":
        pane.state = report_state
    if not pane.cwd and isinstance(report.get("cwd"), str):
        pane.cwd = report["cwd"]
    if not pane.title and isinstance(report.get("title"), str):
        pane.title = report["title"]
    provider, native_id = _extract_agent_identity(report)
    if provider:
        pane.provider = provider
    if native_id:
        pane.native_id = native_id


def _find_session_key(ls_payload: dict, session_name: str) -> Optional[str]:
    sessions = ls_payload.get("sessions")
    if not isinstance(sessions, list) or not sessions:
        return None
    for entry in sessions:
        if isinstance(entry, dict) and (
            entry.get("name") == session_name or entry.get("key") == session_name
        ):
            return entry.get("key")
    raise TeleportError(f"Session '{session_name}' not found.")


def _classify_block(
    block: object, idx: int, session_key: Optional[str]
) -> tuple[Optional[PaneInfo], Optional[str]]:
    """Return `(pane, None)` for a terminal pane, `(None, reason)` if skipped, or `(None, None)` if unrelated."""
    if not isinstance(block, dict):
        return None, None
    if session_key and block.get("session") and block.get("session") != session_key:
        return None, None
    block_id = str(block.get("at") or block.get("id") or f"block-{idx + 1}")
    creator = block.get("creator")
    place = block.get("place") if isinstance(block.get("place"), dict) else {}
    place_kind = str(place.get("kind") or "")
    hidden = bool(block.get("hidden"))
    if creator and creator != "phux.terminal":
        return None, f"{block_id} (creator={creator})"
    if place_kind in ("detached", "hidden") or hidden:
        kind_desc = place_kind or "hidden"
        return None, f"{block_id} (place={kind_desc})"
    return (
        PaneInfo(
            pane_id=str(block.get("at") or block.get("id") or f"@{idx + 1}"),
            tab_id=str(place.get("tab") or block.get("window") or "tab-0"),
            title=str(block.get("title") or block.get("name") or ""),
            cwd=str(block.get("directory") or block.get("cwd") or ""),
            program=str(block.get("program") or ""),
            state=_normalize_state(block.get("activity")),
        ),
        None,
    )


def _parse_session_panes(
    session_name: str, ls_payload: dict, agent_payload: dict
) -> tuple[Optional[str], list[PaneInfo], list[str]]:
    session_key = _find_session_key(ls_payload, session_name)
    agent_index = _parse_agent_index(agent_payload)
    blocks = ls_payload.get("blocks")
    if not isinstance(blocks, list):
        return session_key, [], []
    panes: list[PaneInfo] = []
    skipped_blocks: list[str] = []
    for idx, block in enumerate(blocks):
        pane, skipped = _classify_block(block, idx, session_key)
        if skipped is not None:
            skipped_blocks.append(skipped)
            continue
        if pane is None:
            continue
        _merge_agent_metadata(pane, agent_index.get(pane.pane_id))
        panes.append(pane)
    return session_key, panes, skipped_blocks


def _map_non_git_cwd(
    src_cwd: str,
    src_host: str,
    src_home: str,
    dst_exec: HostExecutor,
    dst_home: str,
    path_map: PathMapStore,
    warnings: list[str],
    *,
    dry_run: bool,
) -> str:
    if not src_cwd:
        return dst_home
    cached = path_map.get_path(src_host, src_cwd, dst_exec.spec.name)
    if cached:
        return cached
    norm_src_home = src_home.rstrip("/")
    mapped: str
    if src_cwd == norm_src_home:
        mapped = dst_home
    elif norm_src_home and src_cwd.startswith(norm_src_home + "/"):
        mapped = dst_home.rstrip("/") + src_cwd[len(norm_src_home) :]
    else:
        mapped = src_cwd

    if dry_run:
        return mapped
    if dst_exec.exists(mapped):
        return mapped
    if mapped == dst_home or mapped.startswith(dst_home.rstrip("/") + "/"):
        try:
            dst_exec.mkdir_p(mapped)
            return mapped
        except OSError as exc:
            warnings.append(
                f"Could not create directory {mapped} on {dst_exec.spec.name} ({exc}); falling back to {dst_home}."
            )
            return dst_home
    warnings.append(
        f"Directory {mapped} does not exist on {dst_exec.spec.name}; falling back to {dst_home}."
    )
    return dst_home


class TeleportEngine:
    """Orchestrates end-to-end session teleportation between hosts."""

    def __init__(
        self,
        *,
        registry: Optional[AdapterRegistry] = None,
        git_sync: Optional[GitSync] = None,
        path_map: Optional[PathMapStore] = None,
        phux_bin: Optional[str] = None,
        executor_factory: Optional[ExecutorFactory] = None,
        hosts_override: Optional[tuple[str, dict[str, HostSpec]]] = None,
    ) -> None:
        self.registry = registry or AdapterRegistry()
        self.git_sync = git_sync or GitSync()
        self.path_map = path_map or PathMapStore()
        self.phux_bin = phux_bin
        self._executor_factory = executor_factory
        self._hosts_override = hosts_override

    def _make_executor(self, spec: HostSpec) -> HostExecutor:
        if self._executor_factory is not None:
            return self._executor_factory(spec)
        return make_executor(spec, phux_bin=self.phux_bin)

    def _resolve_endpoints(
        self, req: TeleportRequest
    ) -> tuple[HostSpec, HostSpec, HostExecutor, HostExecutor, bool]:
        if self._hosts_override is not None:
            local_name, hosts = self._hosts_override
        else:
            local_name, hosts = discover_hosts(phux_bin=self.phux_bin)
        src_spec = resolve_host(req.source_host, req.source_local, local_name, hosts)
        dst_spec = resolve_host(req.target_host, req.target_local, local_name, hosts)
        src_exec = self._make_executor(src_spec)
        dst_exec = self._make_executor(dst_spec)
        same_host = src_spec.name == dst_spec.name and src_spec.local == dst_spec.local
        if not same_host:
            same_host = host_identity(src_exec) == host_identity(dst_exec)
        desired_target = (req.target_session or req.session).strip()
        if same_host and desired_target == req.session:
            raise TeleportError(
                f"Cannot teleport session '{req.session}' onto the same host "
                f"({src_spec.name}) with the same session name. Specify a different "
                "target host or pass --target-session to clone locally."
            )
        return src_spec, dst_spec, src_exec, dst_exec, same_host

    def _inspect_source_session(
        self, session: str, src_exec: HostExecutor
    ) -> tuple[Optional[str], list[PaneInfo], list[str]]:
        ls_res = src_exec.run_phux(["ls", session, "--json"], timeout=30)
        if not ls_res.ok:
            raise TeleportError(
                f"Failed to inspect session '{session}' on {src_exec.spec.name}: "
                f"{ls_res.stderr_text.strip() or f'exit {ls_res.code}'}"
            )
        try:
            ls_payload = json.loads(ls_res.stdout_text)
        except json.JSONDecodeError as exc:
            raise TeleportError(
                f"Invalid JSON from `phux ls {session} --json` on {src_exec.spec.name}: {exc}"
            ) from exc

        agent_payload: dict = {}
        agent_res = src_exec.run_phux(["agent", "list", "--json"], timeout=30)
        if agent_res.ok and agent_res.stdout_text.strip():
            try:
                agent_payload = json.loads(agent_res.stdout_text)
            except json.JSONDecodeError:
                agent_payload = {}

        session_key, panes, skipped_blocks = _parse_session_panes(
            session, ls_payload, agent_payload
        )
        if not panes:
            raise TeleportError(
                f"Session '{session}' on {src_exec.spec.name} has no terminal panes to teleport."
            )
        return session_key, panes, skipped_blocks

    def _inspect_source_busy_panes(
        self, session: str, src_exec: HostExecutor
    ) -> list[PaneInfo]:
        try:
            _key, panes, _skipped = self._inspect_source_session(session, src_exec)
        except TeleportError:
            return []
        return [pane for pane in panes if pane.state == "working"]

    def _list_target_sessions(self, dst_exec: HostExecutor) -> set[str]:
        res = dst_exec.run_phux(["ls", "--json"], timeout=30)
        if not res.ok or not res.stdout_text.strip():
            return set()
        try:
            payload = json.loads(res.stdout_text)
        except json.JSONDecodeError:
            return set()
        names: set[str] = set()
        sessions = payload.get("sessions")
        if isinstance(sessions, list):
            for entry in sessions:
                if isinstance(entry, dict) and isinstance(entry.get("name"), str):
                    names.add(entry["name"])
        return names

    def _sync_session_repos(
        self,
        panes: list[PaneInfo],
        src_exec: HostExecutor,
        dst_exec: HostExecutor,
        req: TeleportRequest,
        progress: ProgressFn,
    ) -> tuple[dict[str, GitSyncResult], list[GitSyncResult]]:
        cwd_to_root: dict[str, Optional[str]] = {}
        snapshots: dict[str, GitSnapshot] = {}
        for pane in panes:
            if not pane.cwd:
                continue
            if pane.cwd not in cwd_to_root:
                snap = self.git_sync.inspect_repo(
                    pane.cwd, src_exec, include_globs=req.include_globs
                )
                if snap is None:
                    cwd_to_root[pane.cwd] = None
                else:
                    cwd_to_root[pane.cwd] = snap.root
                    snapshots.setdefault(snap.root, snap)
            root = cwd_to_root[pane.cwd]
            if root is not None:
                pane.git_root = root
                rel = posixpath.relpath(pane.cwd, root)
                pane.git_rel = "" if rel == "." else rel

        workspace_roots = self.git_sync.default_workspace_roots(
            dst_exec, explicit_root=req.workspace_root
        )
        results_by_root: dict[str, GitSyncResult] = {}
        ordered_results: list[GitSyncResult] = []
        for root, snap in snapshots.items():
            progress(f"Syncing git repo {snap.repo_name} ({snap.branch or snap.head_sha[:8]})…")
            sync_res = self.git_sync.sync_repo(
                snap,
                src_exec,
                dst_exec,
                workspace_roots,
                self.path_map,
                include_globs=req.include_globs,
                dry_run=req.dry_run,
            )
            results_by_root[root] = sync_res
            ordered_results.append(sync_res)
        return results_by_root, ordered_results

    def _compute_target_cwds(
        self,
        panes: list[PaneInfo],
        repos_by_root: dict[str, GitSyncResult],
        src_exec: HostExecutor,
        dst_exec: HostExecutor,
        warnings: list[str],
        *,
        dry_run: bool,
    ) -> dict[str, str]:
        src_home = src_exec.home_dir()
        dst_home = dst_exec.home_dir()
        mapped: dict[str, str] = {}
        for pane in panes:
            if pane.git_root and pane.git_root in repos_by_root:
                target_root = repos_by_root[pane.git_root].target_root
                target_cwd = (
                    posixpath.join(target_root, pane.git_rel)
                    if pane.git_rel
                    else target_root
                )
                if not dry_run and pane.git_rel and not dst_exec.exists(target_cwd):
                    dst_exec.mkdir_p(target_cwd)
                mapped[pane.pane_id] = target_cwd
            else:
                mapped[pane.pane_id] = _map_non_git_cwd(
                    pane.cwd,
                    src_exec.spec.name,
                    src_home,
                    dst_exec,
                    dst_home,
                    self.path_map,
                    warnings,
                    dry_run=dry_run,
                )
        return mapped

    def _prepare_pane_transfers(
        self,
        panes: list[PaneInfo],
        mapped_cwds: dict[str, str],
        src_exec: HostExecutor,
        dst_exec: HostExecutor,
        dest_session: str,
        req: TeleportRequest,
        progress: ProgressFn,
        *,
        same_host: bool = False,
    ) -> list[PaneTransfer]:
        transfers: list[PaneTransfer] = []
        with tempfile.TemporaryDirectory(prefix="phux-teleport-") as staging_str:
            staging_dir = Path(staging_str)
            for idx, pane in enumerate(panes):
                adapter = self.registry.match(pane)
                target_cwd = mapped_cwds[pane.pane_id]
                if req.dry_run:
                    transfers.append(
                        PaneTransfer(
                            source_pane=pane.pane_id,
                            tab_id=pane.tab_id,
                            title=pane.title,
                            source_cwd=pane.cwd,
                            target_cwd=target_cwd,
                            adapter=adapter.name,
                            provider=pane.provider,
                            native_id=pane.native_id,
                        )
                    )
                    continue
                progress(
                    f"Migrating pane {pane.pane_id} via {adapter.name} adapter…"
                )
                bundle = adapter.capture(
                    pane,
                    src_exec,
                    staging_dir,
                    include_scrollback=req.include_scrollback,
                )
                restored = adapter.restore(
                    bundle,
                    target_cwd,
                    dst_exec,
                    session_name=dest_session,
                    pane_index=idx,
                    same_host=same_host,
                    replace=req.replace,
                )
                transfers.append(
                    PaneTransfer(
                        source_pane=pane.pane_id,
                        tab_id=pane.tab_id,
                        title=pane.title,
                        source_cwd=pane.cwd,
                        target_cwd=target_cwd,
                        adapter=adapter.name,
                        provider=pane.provider,
                        native_id=pane.native_id,
                        command=restored.command,
                        warnings=restored.warnings,
                        notes=restored.notes,
                        failed=bool(bundle.failed or restored.failed),
                        non_shell_fallback=(bundle.metadata.get("non_shell") == "1"),
                    )
                )
        return transfers

    @staticmethod
    def _group_transfers_by_tab(
        transfers: list[PaneTransfer],
    ) -> list[list[PaneTransfer]]:
        order: list[str] = []
        tabs: dict[str, list[PaneTransfer]] = {}
        for item in transfers:
            if item.tab_id not in tabs:
                order.append(item.tab_id)
                tabs[item.tab_id] = []
            tabs[item.tab_id].append(item)
        return [tabs[tab_id] for tab_id in order]

    @staticmethod
    def _build_create_pane_args(
        dest_session: str,
        item: PaneTransfer,
        tab_idx: int,
        pane_idx: int,
        tab_seed_pane: Optional[str],
    ) -> list[str]:
        if tab_idx == 0 and pane_idx == 0:
            args = ["new", "--json", "-s", dest_session, "-c", item.target_cwd]
        elif pane_idx == 0:
            args = ["spawn", "--session", dest_session, "-c", item.target_cwd, "--json"]
        else:
            args = [
                "spawn",
                "--target",
                tab_seed_pane or "",
                "--split",
                "vertical",
                "-c",
                item.target_cwd,
                "--json",
            ]
        if item.command:
            args.extend(["--", *item.command])
        return args

    def _recreate_session(
        self,
        dest_session: str,
        transfers: list[PaneTransfer],
        dst_exec: HostExecutor,
        warnings: list[str],
    ) -> None:
        for tab_idx, tab_panes in enumerate(self._group_transfers_by_tab(transfers)):
            tab_seed_pane: Optional[str] = None
            for pane_idx, item in enumerate(tab_panes):
                args = self._build_create_pane_args(
                    dest_session, item, tab_idx, pane_idx, tab_seed_pane
                )
                res = dst_exec.run_phux(args, timeout=30)
                if not res.ok:
                    raise TeleportError(
                        f"Failed to create pane on {dst_exec.spec.name} ({' '.join(args)}): "
                        f"{res.stderr_text.strip() or f'exit {res.code}'}"
                    )
                created_id = _parse_opened_pane_id(res.stdout_text)
                item.target_pane = created_id
                if pane_idx == 0:
                    tab_seed_pane = created_id
                if self._should_rename_pane(item.title):
                    self._rename_pane_best_effort(created_id, item.title, dst_exec, warnings)

    @staticmethod
    def _should_rename_pane(title: str) -> bool:
        return (title or "").strip().lower() not in _DEFAULT_PANE_TITLES

    @staticmethod
    def _rename_pane_best_effort(
        pane_id: str, title: str, dst_exec: HostExecutor, warnings: list[str]
    ) -> None:
        ren = dst_exec.run_phux(["rename", "--", pane_id, title], timeout=15)
        if not ren.ok:
            warnings.append(
                f"Could not rename pane {pane_id} to '{title}': "
                f"{ren.stderr_text.strip() or f'exit {ren.code}'}"
            )

    def _resolve_dest_session(
        self,
        req: TeleportRequest,
        dst_spec: HostSpec,
        dst_exec: HostExecutor,
        warnings: list[str],
    ) -> tuple[str, bool, set[str]]:
        desired_name = (req.target_session or req.session).strip()
        existing = self._list_target_sessions(dst_exec)
        if req.replace and desired_name in existing:
            return desired_name, True, existing
        chosen = choose_session_name(desired_name, existing)
        if chosen != desired_name:
            warnings.append(
                f"Session '{desired_name}' already exists on {dst_spec.name}; "
                f"using '{chosen}' instead."
            )
        return chosen, False, existing

    def _create_or_replace_session(
        self,
        dest_session: str,
        should_replace: bool,
        existing_sessions: set[str],
        transfers: list[PaneTransfer],
        dst_spec: HostSpec,
        dst_exec: HostExecutor,
        warnings: list[str],
        emit: ProgressFn,
    ) -> None:
        if not should_replace:
            emit(f"Creating session '{dest_session}' on {dst_spec.name}…")
            self._recreate_session(dest_session, transfers, dst_exec, warnings)
            return

        tmp_session = f"{dest_session}-teleport-tmp-{uuid.uuid4().hex[:8]}"
        while tmp_session in existing_sessions:
            tmp_session = f"{dest_session}-teleport-tmp-{uuid.uuid4().hex[:8]}"

        emit(f"Staging replacement session '{tmp_session}' on {dst_spec.name}…")
        try:
            self._recreate_session(tmp_session, transfers, dst_exec, warnings)
        except Exception:
            if any(item.target_pane for item in transfers):
                dst_exec.run_phux(["kill", "--yes", "--", tmp_session], timeout=15)
            raise

        emit(f"Replacing existing session '{dest_session}' on {dst_spec.name}…")
        kill_existing = dst_exec.run_phux(["kill", "--yes", "--", dest_session], timeout=30)
        if not kill_existing.ok:
            raise TeleportError(
                f"Failed to replace existing session '{dest_session}' on {dst_spec.name} "
                f"(new session staged as '{tmp_session}'): "
                f"{kill_existing.stderr_text.strip() or f'exit {kill_existing.code}'}"
            )
        ren = dst_exec.run_phux(["rename", "--", tmp_session, dest_session], timeout=30)
        if not ren.ok:
            raise TeleportError(
                f"Removed old '{dest_session}' on {dst_spec.name}, but failed to rename "
                f"staged session '{tmp_session}': {ren.stderr_text.strip() or f'exit {ren.code}'}"
            )

    @staticmethod
    def _collect_incomplete_reasons(
        skipped_blocks: list[str],
        transfers: list[PaneTransfer],
        ordered_repos: list[GitSyncResult],
    ) -> list[str]:
        reasons: list[str] = []
        if skipped_blocks:
            reasons.append(f"{len(skipped_blocks)} skipped non-terminal/detached block(s)")
        for item in transfers:
            if item.failed:
                reasons.append(f"{item.adapter} adapter failed for pane {item.source_pane}")
            if item.non_shell_fallback:
                reasons.append(f"non-shell program on pane {item.source_pane} replaced with shell")
        for repo in ordered_repos:
            if repo.had_error:
                reasons.append(f"git sync error in {repo.source_root}")
        return reasons

    def _finalize_move(
        self,
        req: TeleportRequest,
        src_spec: HostSpec,
        src_exec: HostExecutor,
        session_key: Optional[str],
        dest_session: str,
        incomplete_reasons: list[str],
        warnings: list[str],
        emit: ProgressFn,
    ) -> bool:
        if not req.move:
            return False
        if incomplete_reasons and not req.force:
            summary = "; ".join(incomplete_reasons[:3])
            warnings.append(
                f"Preserved source session '{req.session}' on {src_spec.name} despite --move "
                f"because transfer was incomplete ({summary}). Re-run with --force to override."
            )
            return False
        if not req.force:
            now_busy = self._inspect_source_busy_panes(req.session, src_exec)
            if now_busy:
                names = ", ".join(p.pane_id for p in now_busy)
                warnings.append(
                    f"Preserved source session '{req.session}' on {src_spec.name} despite --move "
                    f"because agent pane(s) became working during teleport: {names}. "
                    "Re-run with --force to override."
                )
                return False
        emit(f"Closing source session '{req.session}' on {src_spec.name}…")
        kill_target = f"^{session_key.lstrip('^')}" if session_key else req.session
        kill_src = src_exec.run_phux(["kill", "--yes", "--", kill_target], timeout=30)
        if kill_src.ok:
            return True
        warnings.append(
            f"Target session '{dest_session}' created, but failed to kill source session "
            f"'{req.session}' on {src_spec.name}: {kill_src.stderr_text.strip() or f'exit {kill_src.code}'}"
        )
        return False

    def run(
        self,
        req: TeleportRequest,
        progress: Optional[ProgressFn] = None,
    ) -> TeleportResult:
        """Execute (or dry-run) a session teleport."""
        emit = progress or (lambda _msg: None)
        if not req.session or not req.session.strip():
            raise TeleportError("Source session name is required.")

        src_spec, dst_spec, src_exec, dst_exec, same_host = self._resolve_endpoints(req)
        emit(f"Inspecting session '{req.session}' on {src_spec.name}…")
        session_key, panes, skipped_blocks = self._inspect_source_session(req.session, src_exec)

        busy = [pane for pane in panes if pane.state == "working"]
        if busy and not req.force:
            raise TeleportBusyError(busy)

        warnings: list[str] = []
        if busy:
            warnings.append(
                f"Forced teleport while {len(busy)} pane(s) reported state=working."
            )
        for skipped in skipped_blocks:
            warnings.append(
                f"Skipped non-terminal/detached block {skipped} in session '{req.session}'."
            )

        repos_by_root, ordered_repos = self._sync_session_repos(
            panes, src_exec, dst_exec, req, emit
        )
        for repo_res in ordered_repos:
            warnings.extend(repo_res.warnings)

        mapped_cwds = self._compute_target_cwds(
            panes, repos_by_root, src_exec, dst_exec, warnings, dry_run=req.dry_run
        )
        dest_session, should_replace, existing_sessions = self._resolve_dest_session(
            req, dst_spec, dst_exec, warnings
        )
        transfers = self._prepare_pane_transfers(
            panes,
            mapped_cwds,
            src_exec,
            dst_exec,
            dest_session,
            req,
            emit,
            same_host=same_host,
        )
        for item in transfers:
            warnings.extend(item.warnings)

        if req.dry_run:
            return TeleportResult(
                ok=True,
                source_host=src_spec.name,
                target_host=dst_spec.name,
                source_session=req.session,
                target_session=dest_session,
                dry_run=True,
                panes=transfers,
                repos=ordered_repos,
                warnings=warnings,
            )

        self._create_or_replace_session(
            dest_session,
            should_replace,
            existing_sessions,
            transfers,
            dst_spec,
            dst_exec,
            warnings,
            emit,
        )
        incomplete_reasons = self._collect_incomplete_reasons(
            skipped_blocks, transfers, ordered_repos
        )
        moved = self._finalize_move(
            req,
            src_spec,
            src_exec,
            session_key,
            dest_session,
            incomplete_reasons,
            warnings,
            emit,
        )

        return TeleportResult(
            ok=True,
            source_host=src_spec.name,
            target_host=dst_spec.name,
            source_session=req.session,
            target_session=dest_session,
            dry_run=False,
            moved=moved,
            panes=transfers,
            repos=ordered_repos,
            warnings=warnings,
        )

    def plan(self, req: TeleportRequest) -> TeleportPlan:
        """Return a dry-run TeleportPlan for `req`."""
        dry_req = TeleportRequest(**{**asdict(req), "dry_run": True})
        res = self.run(dry_req)
        return TeleportPlan(
            source_host=res.source_host,
            target_host=res.target_host,
            source_session=res.source_session,
            target_session=res.target_session,
            move=req.move,
            panes=res.panes,
            repos=res.repos,
            warnings=res.warnings,
        )


def parse_include_globs(
    cli_globs: Optional[list[str]] = None, env_value: Optional[str] = None
) -> list[str]:
    """Merge comma-separated env globs and repeated CLI/input globs."""
    out: list[str] = []
    raw_env = env_value if env_value is not None else os.environ.get("TELEPORT_INCLUDE", "")
    for item in raw_env.split(","):
        cleaned = item.strip()
        if cleaned and cleaned not in out:
            out.append(cleaned)
    for entry in cli_globs or []:
        for item in str(entry).split(","):
            cleaned = item.strip()
            if cleaned and cleaned not in out:
                out.append(cleaned)
    return out
