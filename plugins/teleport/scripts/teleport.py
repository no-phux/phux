#!/usr/bin/env python3
"""phux-teleport entrypoint supporting stdio-v1 (`talk`), legacy (`cli`), and direct CLI flags."""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import sys
from typing import Callable, Optional, TextIO

# Ensure sibling modules resolve regardless of caller working directory.
_SCRIPTS_DIR = str(Path(__file__).resolve().parent)
if _SCRIPTS_DIR not in sys.path:
    sys.path.insert(0, _SCRIPTS_DIR)

from engine import (
    TeleportEngine,
    TeleportError,
    TeleportRequest,
    TeleportResult,
    parse_include_globs,
)
from hosts import HostSpec, PathMapStore, discover_hosts

MAX_FRAME_BYTES = 65536
MAX_NOTIFY_CHARS = 500

EngineFactory = Callable[[Optional[str]], TeleportEngine]
DiscoverFn = Callable[[], tuple[str, dict[str, HostSpec]]]


class ProtocolError(RuntimeError):
    """Raised when the stdio-v1 host sends an unexpected or malformed frame."""


class StdioDialogue:
    """Sequential, non-pipelined stdio-v1 JSON-lines dialogue client."""

    def __init__(self, stdin: TextIO, stdout: TextIO) -> None:
        self._in = stdin
        self._out = stdout
        self._next_id = 1
        hello = self._read_frame()
        if hello.get("type") != "hello" or hello.get("protocol") != "stdio-v1":
            raise ProtocolError("expected stdio-v1 hello frame")
        self.context: dict = hello.get("context") if isinstance(hello.get("context"), dict) else {}
        caps = hello.get("capabilities")
        self.capabilities: set[str] = (
            {str(c) for c in caps if isinstance(c, str)} if isinstance(caps, list) else set()
        )
        raw_state = hello.get("state_path")
        self.state_path: Optional[str] = (
            raw_state if isinstance(raw_state, str) and raw_state else os.environ.get("PHUX_PLUGIN_STATE")
        )

    def _read_frame(self) -> dict:
        line = self._in.readline()
        if not line:
            raise ProtocolError("unexpected EOF reading stdio-v1 frame")
        if len(line.encode("utf-8")) > MAX_FRAME_BYTES + 1:
            raise ProtocolError("incoming stdio-v1 frame exceeded 64 KiB limit")
        try:
            frame = json.loads(line)
        except json.JSONDecodeError as exc:
            raise ProtocolError(f"invalid JSON frame: {exc}") from exc
        if not isinstance(frame, dict):
            raise ProtocolError("stdio-v1 frame must be a JSON object")
        return frame

    def _write_frame(self, frame: dict) -> None:
        encoded = json.dumps(frame, ensure_ascii=True, separators=(",", ":"))
        if len(encoded.encode("utf-8")) > MAX_FRAME_BYTES:
            raise ProtocolError("outgoing stdio-v1 frame exceeded 64 KiB limit")
        self._out.write(encoded + "\n")
        self._out.flush()

    def request(self, capability: str, effect: dict) -> dict:
        """Send one effect request and wait synchronously for its correlated reply."""
        if capability not in self.capabilities:
            return {"status": "unsupported", "reason": f"missing capability {capability}"}
        req_id = self._next_id
        self._next_id += 1
        self._write_frame({"type": "request", "id": req_id, "effect": effect})
        reply = self._read_frame()
        if reply.get("type") != "reply" or reply.get("id") != req_id:
            raise ProtocolError(f"uncorrelated reply for request {req_id}: {reply!r}")
        result = reply.get("result")
        if not isinstance(result, dict):
            raise ProtocolError(f"malformed reply result for request {req_id}")
        return result

    def notify(self, message: str, *, error: bool = False) -> None:
        """Send a bounded client.notify frame if the client supports it."""
        if "client.notify" not in self.capabilities:
            return
        trimmed = " ".join(message.split())[:MAX_NOTIFY_CHARS]
        if not trimmed:
            return
        self.request(
            "client.notify",
            {"effect": "notify", "message": trimmed, "error": bool(error)},
        )

    def pick(self, title: str, items: list[dict[str, str]]) -> Optional[str]:
        """Prompt the user with client.pick and return chosen item ID or None if cancelled."""
        result = self.request(
            "client.pick",
            {"effect": "pick", "title": title, "items": items},
        )
        status = result.get("status")
        if status == "cancelled":
            return None
        if status != "success":
            reason = result.get("reason") or status or "pick failed"
            raise TeleportError(f"Host picker failed: {reason}")
        value = result.get("value")
        if not isinstance(value, dict) or not isinstance(value.get("id"), str):
            raise ProtocolError(f"unexpected pick reply value: {value!r}")
        return value["id"]

    def complete(self, message: str) -> None:
        """Emit the terminal complete frame."""
        trimmed = " ".join(message.split())[:MAX_NOTIFY_CHARS]
        self._write_frame({"type": "complete", "message": trimmed})


def _extract_context_fields(context: dict) -> tuple[dict, dict]:
    target = context.get("target")
    inp = context.get("input")
    return (
        target if isinstance(target, dict) else {},
        inp if isinstance(inp, dict) else {},
    )


def _as_bool(value: object, default: bool = False) -> bool:
    if isinstance(value, bool):
        return value
    if isinstance(value, str):
        low = value.strip().lower()
        if low in ("1", "true", "yes", "on"):
            return True
        if low in ("0", "false", "no", "off"):
            return False
    return default


def _first_non_empty(*values: object) -> str:
    for val in values:
        if isinstance(val, str) and val.strip():
            return val.strip()
    return ""


def _coerce_include_list(raw: object) -> list[str]:
    if isinstance(raw, list):
        return [str(item) for item in raw]
    if isinstance(raw, str) and raw.strip():
        return [raw]
    return []


def _resolve_context_source_host(
    target: dict, inp: dict, local_name: str
) -> tuple[str, bool]:
    explicit_src = _first_non_empty(inp.get("source_host"))
    if explicit_src:
        if "source_local" in inp:
            return explicit_src, _as_bool(inp.get("source_local"), default=True)
        return explicit_src, explicit_src in ("", "local", local_name)

    route = _first_non_empty(target.get("route"))
    if route and route.lower() != "local":
        return route, False

    src_host = _first_non_empty(target.get("satellite"), target.get("host"), local_name)
    if "source_local" in inp:
        src_local = _as_bool(inp.get("source_local"), default=True)
    else:
        src_local = src_host in ("", "local", local_name)
    return src_host, src_local


def _resolve_context_target_host(
    inp: dict,
    local_name: str,
    override_host: Optional[str],
    override_local: Optional[bool],
) -> tuple[str, bool]:
    if override_host is not None:
        return override_host, bool(override_local)
    dst_host = _first_non_empty(inp.get("target_host"), inp.get("to"))
    if "target_local" in inp:
        dst_local = _as_bool(inp.get("target_local"), default=False)
    else:
        dst_local = dst_host in ("local", local_name)
    return dst_host, dst_local


def _build_request_from_context(
    target: dict,
    inp: dict,
    local_name: str,
    *,
    override_target_host: Optional[str] = None,
    override_target_local: Optional[bool] = None,
) -> TeleportRequest:
    session = _first_non_empty(
        inp.get("source_session"),
        inp.get("session"),
        target.get("session_name"),
        target.get("session"),
    )
    if not session:
        raise TeleportError(
            "No source session specified (missing input.source_session / target.session_name)."
        )
    src_host, src_local = _resolve_context_source_host(target, inp, local_name)
    dst_host, dst_local = _resolve_context_target_host(
        inp, local_name, override_target_host, override_target_local
    )
    include_list = _coerce_include_list(inp.get("include") or inp.get("include_globs"))
    target_session = _first_non_empty(inp.get("target_session")) or None
    workspace_root = _first_non_empty(
        inp.get("workspace_root"),
        os.environ.get("TELEPORT_DIR"),
        os.environ.get("TELEPORT_WORKSPACE_ROOT"),
    ) or None

    return TeleportRequest(
        session=session,
        source_host=src_host,
        source_local=src_local,
        target_host=dst_host,
        target_local=dst_local,
        target_session=target_session,
        move=_as_bool(inp.get("move"), default=False),
        force=_as_bool(inp.get("force"), default=False),
        dry_run=_as_bool(inp.get("dry_run"), default=False),
        include_globs=parse_include_globs(include_list),
        include_scrollback=_as_bool(inp.get("include_scrollback"), default=True),
        workspace_root=workspace_root,
        replace=_as_bool(inp.get("replace"), default=False),
    )


def _pick_target_host(
    dialogue: StdioDialogue,
    src_host: str,
    src_local: bool,
    local_name: str,
    hosts: dict[str, HostSpec],
) -> Optional[HostSpec]:
    items: list[dict[str, str]] = []
    candidates: dict[str, HostSpec] = {}
    for name in sorted(hosts):
        spec = hosts[name]
        if spec.name == src_host and spec.local == src_local:
            continue
        detail = "local host" if spec.local else (spec.ssh or spec.endpoint or spec.role or "remote")
        items.append({"id": spec.name, "label": spec.name, "detail": detail})
        candidates[spec.name] = spec
    if not items:
        raise TeleportError(
            "No other phux hosts registered. Add one with `phux host add user@host`."
        )
    chosen_id = dialogue.pick("Teleport session to…", items)
    if chosen_id is None:
        return None
    if chosen_id not in candidates:
        raise ProtocolError(f"picker returned unknown host ID: {chosen_id!r}")
    return candidates[chosen_id]


def _default_engine(state_dir: Optional[str]) -> TeleportEngine:
    return TeleportEngine(path_map=PathMapStore(state_dir=state_dir))


def _resolve_talk_target(
    dialogue: StdioDialogue,
    target: dict,
    inp: dict,
    local_name: str,
    hosts: dict[str, HostSpec],
) -> tuple[bool, Optional[str], Optional[bool]]:
    """Return `(cancelled, override_host, override_local)` for `talk` mode."""
    has_explicit_target = bool(_first_non_empty(inp.get("target_host"))) or (
        inp.get("target_local") is True
    )
    if has_explicit_target:
        return False, None, None
    src_host, src_local = _resolve_context_source_host(target, inp, local_name)
    chosen = _pick_target_host(dialogue, src_host, src_local, local_name, hosts)
    if chosen is None:
        return True, None, None
    return False, chosen.name, chosen.local


def _format_talk_final_message(result: TeleportResult) -> str:
    summary = result.summary()
    if not result.warnings:
        return summary
    inline = "; ".join(result.warnings[:3])
    if len(result.warnings) > 3:
        inline += f" (+{len(result.warnings) - 3} more)"
    return f"{summary.rstrip('.')}; warnings: {inline}"


def run_talk(
    stdin: TextIO = sys.stdin,
    stdout: TextIO = sys.stdout,
    stderr: TextIO = sys.stderr,
    *,
    engine_factory: Optional[EngineFactory] = None,
    discover_fn: Optional[DiscoverFn] = None,
) -> int:
    """Execute the `stdio-v1` interactive plugin action."""
    dialogue: Optional[StdioDialogue] = None
    try:
        dialogue = StdioDialogue(stdin, stdout)
        target, inp = _extract_context_fields(dialogue.context)
        local_name, hosts = (discover_fn or discover_hosts)()
        cancelled, override_host, override_local = _resolve_talk_target(
            dialogue, target, inp, local_name, hosts
        )
        if cancelled:
            dialogue.complete("Teleport cancelled")
            return 0
        req = _build_request_from_context(
            target,
            inp,
            local_name,
            override_target_host=override_host,
            override_target_local=override_local,
        )
        target_label = req.target_host or ("local" if req.target_local else "target")
        dialogue.notify(f"Teleporting '{req.session}' -> {target_label}...", error=False)
        engine = (engine_factory or _default_engine)(dialogue.state_path)
        result = engine.run(req)
        final_msg = _format_talk_final_message(result)
        dialogue.notify(final_msg, error=(not result.ok))
        dialogue.complete(final_msg)
        return 0
    except (TeleportError, ProtocolError, OSError, RuntimeError, ValueError) as exc:
        msg = str(exc)
        if dialogue is not None and not isinstance(exc, ProtocolError):
            try:
                dialogue.notify(msg, error=True)
            except (ProtocolError, OSError):
                pass
        stderr.write(f"phux-teleport: {msg}\n")
        return 1


def run_cli_action(
    env: Optional[dict[str, str]] = None,
    stdout: TextIO = sys.stdout,
    stderr: TextIO = sys.stderr,
    *,
    engine_factory: Optional[EngineFactory] = None,
    discover_fn: Optional[DiscoverFn] = None,
) -> int:
    """Execute the `legacy` plugin action using PHUX_ACTION_CONTEXT."""
    environ = env if env is not None else os.environ
    raw_ctx = environ.get("PHUX_ACTION_CONTEXT", "").strip()
    if not raw_ctx:
        stderr.write("phux-teleport: PHUX_ACTION_CONTEXT is not set\n")
        return 1
    try:
        context = json.loads(raw_ctx)
        if not isinstance(context, dict):
            raise TeleportError("PHUX_ACTION_CONTEXT must be a JSON object")
        target, inp = _extract_context_fields(context)
        local_name, _hosts = (discover_fn or discover_hosts)()
        req = _build_request_from_context(target, inp, local_name)
        if not req.target_host and not req.target_local:
            raise TeleportError("target_host is required in action input JSON.")
        engine = (engine_factory or _default_engine)(environ.get("PHUX_PLUGIN_STATE"))
        result = engine.run(req)
        stdout.write(json.dumps(result.to_dict(), indent=2) + "\n")
        stdout.flush()
        return 0
    except (json.JSONDecodeError, TeleportError, OSError, RuntimeError, ValueError) as exc:
        stderr.write(f"phux-teleport: {exc}\n")
        return 1


def _build_arg_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="phux-teleport",
        description="Teleport a phux session, git state, and agent conversations between hosts.",
    )
    parser.add_argument("--session", "-s", required=True, help="Source session name")
    parser.add_argument(
        "--from",
        dest="source_host",
        default="",
        help="Source host name or user@host (default: local)",
    )
    parser.add_argument(
        "--to",
        dest="target_host",
        required=True,
        help="Target host name or user@host (or 'local')",
    )
    parser.add_argument("--target-session", help="Optional session name on target host")
    parser.add_argument(
        "--move",
        action="store_true",
        help="Kill source session after target creation succeeds",
    )
    parser.add_argument(
        "--force",
        action="store_true",
        help="Proceed even if an agent pane is currently working",
    )
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="Inspect and plan without mutating the target host",
    )
    parser.add_argument(
        "--include",
        action="append",
        default=[],
        help="Gitignored file glob(s) to copy (e.g. --include .env --include .dev.vars)",
    )
    parser.add_argument(
        "--no-scrollback",
        action="store_true",
        help="Skip capturing scrollback for plain shell panes",
    )
    parser.add_argument(
        "--workspace-root",
        default=None,
        help="Target workspace root for cloning new repositories",
    )
    parser.add_argument(
        "--replace",
        action="store_true",
        help="Replace an existing session with the same name on target",
    )
    parser.add_argument(
        "--json",
        dest="as_json",
        action="store_true",
        help="Output machine-readable JSON",
    )
    return parser


def run_direct_cli(
    argv: list[str],
    stdout: TextIO = sys.stdout,
    stderr: TextIO = sys.stderr,
    *,
    engine_factory: Optional[EngineFactory] = None,
    discover_fn: Optional[DiscoverFn] = None,
) -> int:
    """Execute direct CLI invocation with flags."""
    parser = _build_arg_parser()
    args = parser.parse_args(argv)
    try:
        local_name, _hosts = (discover_fn or discover_hosts)()
        src_host = (args.source_host or "").strip()
        dst_host = (args.target_host or "").strip()
        req = TeleportRequest(
            session=args.session.strip(),
            source_host=src_host or local_name,
            source_local=src_host in ("", "local", local_name),
            target_host=dst_host,
            target_local=dst_host in ("local", local_name),
            target_session=args.target_session,
            move=bool(args.move),
            force=bool(args.force),
            dry_run=bool(args.dry_run),
            include_globs=parse_include_globs(args.include),
            include_scrollback=not args.no_scrollback,
            workspace_root=args.workspace_root or os.environ.get("TELEPORT_DIR") or os.environ.get("TELEPORT_WORKSPACE_ROOT"),
            replace=bool(args.replace),
        )
        engine = (engine_factory or _default_engine)(os.environ.get("PHUX_PLUGIN_STATE"))
        result = engine.run(req)
        if args.as_json:
            stdout.write(json.dumps(result.to_dict(), indent=2) + "\n")
        else:
            stdout.write(result.summary() + "\n")
            for warn in result.warnings:
                stdout.write(f"warning: {warn}\n")
        stdout.flush()
        return 0
    except (TeleportError, OSError, RuntimeError, ValueError) as exc:
        stderr.write(f"phux-teleport: {exc}\n")
        return 1


def main(argv: Optional[list[str]] = None) -> int:
    args = list(sys.argv[1:] if argv is None else argv)
    if args and args[0] == "talk":
        return run_talk()
    if args and args[0] == "cli":
        return run_cli_action()
    return run_direct_cli(args)


if __name__ == "__main__":
    sys.exit(main())
