"""Unit and integration tests for plugins/teleport."""

from __future__ import annotations

import io
import json
import os
from pathlib import Path
import select
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import time
import unittest
from unittest import mock

SCRIPTS_DIR = Path(__file__).resolve().parent
PLUGIN_ROOT = SCRIPTS_DIR.parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

from adapters import (
    AdapterRegistry,
    AgentAdapter,
    AgentBundle,
    ClaudeCodeAdapter,
    CodexAdapter,
    GitSync,
    OpenCodeAdapter,
    PaneInfo,
    RestoreResult,
    ShellAdapter,
    encode_claude_project_dir,
    normalize_git_url,
    redact_git_url,
    rewrite_claude_jsonl,
    rewrite_codex_jsonl,
    rewrite_jsonl_cwd,
    safe_extract_tar,
    validate_native_id,
    validate_tar_bytes,
)
from engine import (
    TeleportBusyError,
    TeleportEngine,
    TeleportError,
    TeleportRequest,
    TeleportResult,
    choose_session_name,
)
from hosts import (
    CmdResult,
    HostExecutor,
    HostSpec,
    LocalExecutor,
    PathMapStore,
    SshExecutor,
    _validate_ssh_dest,
    host_identity,
)
import teleport as teleport_mod


def _isolated_git_env(extra: dict[str, str] | None = None) -> dict[str, str]:
    env = os.environ.copy()
    env["GIT_CONFIG_GLOBAL"] = "/dev/null"
    env["GIT_CONFIG_NOSYSTEM"] = "1"
    env.setdefault("GIT_AUTHOR_NAME", "Teleport Test")
    env.setdefault("GIT_AUTHOR_EMAIL", "test@phux.dev")
    env.setdefault("GIT_COMMITTER_NAME", "Teleport Test")
    env.setdefault("GIT_COMMITTER_EMAIL", "test@phux.dev")
    if extra:
        env.update(extra)
    return env


def _git(repo: Path, *args: str) -> str:
    proc = subprocess.run(
        ["git", *args],
        cwd=str(repo),
        env=_isolated_git_env(),
        capture_output=True,
        text=True,
        timeout=30,
        check=True,
    )
    return proc.stdout.strip()


def _readline_with_timeout(stream, timeout: float = 10.0) -> str:
    deadline = time.monotonic() + timeout
    while True:
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise TimeoutError(f"timed out after {timeout}s waiting for subprocess output")
        ready, _, _ = select.select([stream], [], [], remaining)
        if ready:
            return stream.readline()


class FakeHostExecutor(HostExecutor):
    """In-memory + local-dir backed fake HostExecutor for deterministic tests."""

    def __init__(
        self,
        spec: HostSpec,
        home: Path,
        *,
        phux_handler=None,
        cmd_handler=None,
    ) -> None:
        self.spec = spec
        self._home = home
        self._home.mkdir(parents=True, exist_ok=True)
        self._local = LocalExecutor(spec)
        self._phux_handler = phux_handler
        self._cmd_handler = cmd_handler
        self.phux_calls: list[list[str]] = []
        self.cmd_calls: list[tuple[list[str], str | None]] = []

    def home_dir(self) -> str:
        return str(self._home)

    def read_file(self, path: str) -> bytes:
        return self._local.read_file(path)

    def write_file(self, path: str, data: bytes, mode: int = 0o600) -> None:
        self._local.write_file(path, data, mode=mode)

    def mkdir_p(self, path: str) -> None:
        self._local.mkdir_p(path)

    def exists(self, path: str) -> bool:
        return self._local.exists(path)

    def run(
        self,
        argv: list[str],
        cwd: str | None = None,
        stdin_bytes: bytes | None = None,
        timeout: int = 60,
        env_extra: dict[str, str] | None = None,
    ) -> CmdResult:
        self.cmd_calls.append((list(argv), cwd))
        if self._cmd_handler is not None:
            handled = self._cmd_handler(argv, cwd, stdin_bytes)
            if handled is not None:
                return handled
        return self._local.run(
            argv, cwd=cwd, stdin_bytes=stdin_bytes, timeout=timeout, env_extra=env_extra
        )

    def run_phux(
        self,
        args: list[str],
        stdin_bytes: bytes | None = None,
        timeout: int = 30,
    ) -> CmdResult:
        self.phux_calls.append(list(args))
        if self._phux_handler is not None:
            return self._phux_handler(args)
        return CmdResult(0, b"{}", b"")


class _IsolatedEnvMixin:
    """Ensure every test runs with isolated HOME, XDG_STATE_HOME, and git config."""

    tmp: Path
    _env_patcher: mock._patch_dict

    def _start_env_isolation(self) -> None:
        iso_home = self.tmp / "iso-home"
        iso_state = self.tmp / "iso-state"
        iso_home.mkdir(parents=True, exist_ok=True)
        iso_state.mkdir(parents=True, exist_ok=True)
        self._env_patcher = mock.patch.dict(
            os.environ,
            {
                "HOME": str(iso_home),
                "XDG_STATE_HOME": str(iso_state),
                "GIT_CONFIG_GLOBAL": "/dev/null",
                "GIT_CONFIG_NOSYSTEM": "1",
            },
        )
        self._env_patcher.start()

    def _stop_env_isolation(self) -> None:
        self._env_patcher.stop()


class TestGitSync(_IsolatedEnvMixin, unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = Path(tempfile.mkdtemp(prefix="teleport-git-test-"))
        self._start_env_isolation()
        self.state_dir = self.tmp / "state"
        self.path_map = PathMapStore(self.state_dir)
        self.git_sync = GitSync()

    def tearDown(self) -> None:
        self._stop_env_isolation()
        shutil.rmtree(self.tmp, ignore_errors=True)

    def _init_origin_and_src(self) -> tuple[Path, Path]:
        origin = self.tmp / "origin.git"
        origin.mkdir()
        _git(origin, "init", "--bare", "-b", "main")

        src = self.tmp / "src-ws" / "demo-repo"
        src.mkdir(parents=True)
        _git(src, "init", "-b", "main")
        _git(src, "remote", "add", "origin", str(origin))
        (src / "README.md").write_text("hello\n", encoding="utf-8")
        (src / ".gitignore").write_text(".env\n.dev.vars\n", encoding="utf-8")
        (src / "blob.bin").write_bytes(b"\x00\x01\x02hello")
        _git(src, "add", ".")
        _git(src, "commit", "-m", "initial")
        _git(src, "push", "-u", "origin", "main")
        return origin, src

    def test_normalize_git_url(self) -> None:
        expected = "github.com/no-phux/phux"
        variants = [
            "git@github.com:no-phux/phux.git",
            "https://github.com/no-phux/phux",
            "https://GITHUB.COM/no-phux/phux.git/",
            "ssh://git@github.com:22/no-phux/phux.git",
            "https://github.com:443/no-phux/phux.git",
        ]
        for url in variants:
            self.assertEqual(normalize_git_url(url), expected, url)
        self.assertNotEqual(
            normalize_git_url("https://github.com:8443/no-phux/phux.git"),
            expected,
        )

    def test_safe_tar_rejects_traversal_and_unsafe_links(self) -> None:
        def build_tar(name: str, *, linkname: str | None = None) -> bytes:
            buf = io.BytesIO()
            with tarfile.open(fileobj=buf, mode="w") as tf:
                info = tarfile.TarInfo(name=name)
                if linkname is not None:
                    info.type = tarfile.SYMTYPE
                    info.linkname = linkname
                    tf.addfile(info)
                else:
                    data = b"pwn"
                    info.size = len(data)
                    tf.addfile(info, io.BytesIO(data))
            return buf.getvalue()

        for bad in (
            build_tar("../escape.txt"),
            build_tar("sub/../../escape.txt"),
            build_tar("/etc/passwd"),
            build_tar("link", linkname="/etc/passwd"),
            build_tar("link", linkname="../../escape"),
        ):
            with self.assertRaises(ValueError):
                validate_tar_bytes(bad)
            with self.assertRaises(ValueError):
                safe_extract_tar(bad, self.tmp / "extract")

        good = build_tar("nested/ok.txt")
        dest = self.tmp / "extract-ok"
        dest.mkdir()
        names = safe_extract_tar(good, dest)
        self.assertEqual(names, ["nested/ok.txt"])
        self.assertEqual((dest / "nested" / "ok.txt").read_bytes(), b"pwn")

    def test_sync_fresh_clone_with_unpushed_commit_diffs_binary_untracked_and_globs(self) -> None:
        _origin, src = self._init_origin_and_src()
        # Create an unpushed branch and commit ahead of origin.
        _git(src, "checkout", "-b", "feat/teleport")
        (src / "feature.txt").write_text("committed ahead\n", encoding="utf-8")
        _git(src, "add", "feature.txt")
        _git(src, "commit", "-m", "unpushed feature commit")
        expected_sha = _git(src, "rev-parse", "HEAD")

        # Staged change, unstaged change, binary diff, untracked file, ignored env files.
        (src / "staged.txt").write_text("staged line\n", encoding="utf-8")
        _git(src, "add", "staged.txt")
        (src / "README.md").write_text("hello modified\n", encoding="utf-8")
        (src / "blob.bin").write_bytes(b"\x00\xff\xfe\x03updated-binary")
        (src / "untracked.txt").write_text("new untracked\n", encoding="utf-8")
        (src / ".env").write_text("SECRET=1\n", encoding="utf-8")
        (src / ".dev.vars").write_text("SKIP_ME=1\n", encoding="utf-8")

        src_exec = LocalExecutor(HostSpec(name="src-box", local=True))
        dst_home = self.tmp / "dst-home"
        dst_ws = dst_home / "workspace"
        dst_ws.mkdir(parents=True)
        dst_exec = FakeHostExecutor(HostSpec(name="dst-box", local=False), dst_home)

        snap = self.git_sync.inspect_repo(str(src), src_exec, include_globs=[".env"])
        self.assertIsNotNone(snap)
        assert snap is not None
        self.assertEqual(snap.branch, "feat/teleport")
        self.assertEqual(snap.head_sha, expected_sha)
        self.assertIn(".env", snap.included_extra_files)
        self.assertIn(".dev.vars", snap.skipped_ignored_files)

        res = self.git_sync.sync_repo(
            snap,
            src_exec,
            dst_exec,
            [str(dst_ws)],
            self.path_map,
            include_globs=[".env"],
        )
        dst_repo = Path(res.target_root)
        self.assertTrue(res.cloned)
        self.assertFalse(res.created_worktree)
        self.assertTrue(res.applied_patch)
        self.assertEqual(_git(dst_repo, "rev-parse", "HEAD"), expected_sha)
        self.assertEqual(_git(dst_repo, "symbolic-ref", "--short", "HEAD"), "feat/teleport")
        self.assertEqual((dst_repo / "README.md").read_text(encoding="utf-8"), "hello modified\n")
        self.assertEqual((dst_repo / "staged.txt").read_text(encoding="utf-8"), "staged line\n")
        self.assertEqual((dst_repo / "blob.bin").read_bytes(), b"\x00\xff\xfe\x03updated-binary")
        self.assertEqual((dst_repo / "untracked.txt").read_text(encoding="utf-8"), "new untracked\n")
        self.assertEqual((dst_repo / ".env").read_text(encoding="utf-8"), "SECRET=1\n")
        self.assertFalse((dst_repo / ".dev.vars").exists())
        self.assertTrue(any(".dev.vars" in w for w in res.warnings))

    def test_sync_existing_clean_same_branch_fast_forwards(self) -> None:
        origin, src = self._init_origin_and_src()
        dst_home = self.tmp / "dst-home"
        dst_ws = dst_home / "workspace"
        dst_ws.mkdir(parents=True)
        dst_existing = dst_ws / "demo-repo"
        _git(dst_ws, "clone", str(origin), str(dst_existing))

        # Advance source on main without pushing.
        (src / "README.md").write_text("v2\n", encoding="utf-8")
        _git(src, "add", "README.md")
        _git(src, "commit", "-m", "advance main")
        new_sha = _git(src, "rev-parse", "HEAD")

        src_exec = LocalExecutor(HostSpec(name="src-box", local=True))
        dst_exec = LocalExecutor(HostSpec(name="dst-box", local=True))
        snap = self.git_sync.inspect_repo(str(src), src_exec)
        assert snap is not None

        res = self.git_sync.sync_repo(snap, src_exec, dst_exec, [str(dst_ws)], self.path_map)
        self.assertFalse(res.created_worktree)
        self.assertFalse(res.cloned)
        self.assertEqual(Path(res.target_root).resolve(), dst_existing.resolve())
        self.assertEqual(_git(dst_existing, "rev-parse", "HEAD"), new_sha)

    def test_sync_existing_dirty_or_different_branch_creates_sibling_worktree(self) -> None:
        origin, src = self._init_origin_and_src()
        dst_ws = self.tmp / "dst-ws"
        dst_ws.mkdir()
        dst_existing = dst_ws / "demo-repo"
        _git(dst_ws, "clone", str(origin), str(dst_existing))

        # Case 1: target checkout is dirty on main.
        (dst_existing / "README.md").write_text("precious target wip\n", encoding="utf-8")
        (src / "README.md").write_text("source edit\n", encoding="utf-8")

        src_exec = LocalExecutor(HostSpec(name="src-box", local=True))
        dst_exec = LocalExecutor(HostSpec(name="dst-box", local=True))
        snap = self.git_sync.inspect_repo(str(src), src_exec)
        assert snap is not None

        res = self.git_sync.sync_repo(snap, src_exec, dst_exec, [str(dst_ws)], self.path_map)
        self.assertTrue(res.created_worktree)
        self.assertIn(".teleport-worktrees", res.target_root)
        # Original target WIP is untouched!
        self.assertEqual((dst_existing / "README.md").read_text(encoding="utf-8"), "precious target wip\n")
        # Worktree received source's edit!
        self.assertEqual((Path(res.target_root) / "README.md").read_text(encoding="utf-8"), "source edit\n")

        # Case 2: target checkout is clean but on a different branch.
        _git(dst_existing, "checkout", "--", "README.md")
        _git(dst_existing, "checkout", "-b", "other-branch")
        _git(src, "checkout", "-b", "feat/worktree-branch")
        (src / "branch_file.txt").write_text("from feat\n", encoding="utf-8")
        _git(src, "add", "branch_file.txt")
        _git(src, "commit", "-m", "feat commit")

        snap2 = self.git_sync.inspect_repo(str(src), src_exec)
        assert snap2 is not None
        res2 = self.git_sync.sync_repo(snap2, src_exec, dst_exec, [str(dst_ws)], self.path_map)
        self.assertTrue(res2.created_worktree)
        self.assertEqual(_git(dst_existing, "symbolic-ref", "--short", "HEAD"), "other-branch")
        self.assertEqual((Path(res2.target_root) / "branch_file.txt").read_text(encoding="utf-8"), "from feat\n")

    def test_target_existing_env_and_show_untracked_no_never_clobber(self) -> None:
        origin, src = self._init_origin_and_src()
        dst_ws = self.tmp / "dst-ws-protect"
        dst_ws.mkdir()
        dst_existing = dst_ws / "demo-repo"
        _git(dst_ws, "clone", str(origin), str(dst_existing))

        # Case A: target checkout has its own gitignored .env, and source includes .env.
        (dst_existing / ".env").write_text("TARGET_SECRET=keep-me\n", encoding="utf-8")
        (src / ".env").write_text("SOURCE_SECRET=from-src\n", encoding="utf-8")

        src_exec = LocalExecutor(HostSpec(name="src-box", local=True))
        dst_exec = LocalExecutor(HostSpec(name="dst-box", local=True))
        snap = self.git_sync.inspect_repo(str(src), src_exec, include_globs=[".env"])
        assert snap is not None

        res = self.git_sync.sync_repo(
            snap, src_exec, dst_exec, [str(dst_ws)], self.path_map, include_globs=[".env"]
        )
        self.assertTrue(res.created_worktree)
        self.assertEqual(
            (dst_existing / ".env").read_text(encoding="utf-8"),
            "TARGET_SECRET=keep-me\n",
        )
        self.assertEqual(
            (Path(res.target_root) / ".env").read_text(encoding="utf-8"),
            "SOURCE_SECRET=from-src\n",
        )

        # Case B: target repo sets status.showUntrackedFiles=no and has an untracked file.
        (dst_existing / ".env").unlink()
        (src / ".env").unlink()
        _git(dst_existing, "config", "status.showUntrackedFiles", "no")
        (dst_existing / "target-untracked.txt").write_text("precious untracked\n", encoding="utf-8")
        (src / "README.md").write_text("src update\n", encoding="utf-8")

        snap_b = self.git_sync.inspect_repo(str(src), src_exec)
        assert snap_b is not None
        res_b = self.git_sync.sync_repo(snap_b, src_exec, dst_exec, [str(dst_ws)], self.path_map)
        self.assertTrue(res_b.created_worktree)
        self.assertEqual(
            (dst_existing / "target-untracked.txt").read_text(encoding="utf-8"),
            "precious untracked\n",
        )
        self.assertEqual((dst_existing / "README.md").read_text(encoding="utf-8"), "hello\n")

    def test_git_diff_failure_raises_and_url_validation_and_redaction(self) -> None:
        _origin, src = self._init_origin_and_src()

        def fail_diff(argv, cwd, stdin_bytes):
            if argv[:2] == ["git", "diff"]:
                return CmdResult(128, b"", b"fatal: bad object HEAD")
            return None

        src_exec = FakeHostExecutor(
            HostSpec("src-box", True), self.tmp / "src-h", cmd_handler=fail_diff
        )
        with self.assertRaises(RuntimeError) as ctx:
            self.git_sync.inspect_repo(str(src), src_exec)
        self.assertIn("git diff failed", str(ctx.exception))

        # Reject option-injecting remote URLs (e.g. crafted .git/config).
        _git(src, "config", "remote.origin.url", "--upload-pack=touch /tmp/pwn")
        real_src = LocalExecutor(HostSpec("src-box", True))
        bad_snap = self.git_sync.inspect_repo(str(src), real_src)
        assert bad_snap is not None
        dst_exec = FakeHostExecutor(HostSpec("dst-box", False), self.tmp / "dst-h")
        with self.assertRaises(ValueError):
            self.git_sync.sync_repo(
                bad_snap, real_src, dst_exec, [str(self.tmp / "dst-h" / "workspace")], self.path_map
            )

        self.assertEqual(
            redact_git_url("https://alice:s3cr3t@github.com/org/repo.git"),
            "https://***@github.com/org/repo.git",
        )
        self.assertEqual(
            redact_git_url("https://ghp_token123@github.com/org/repo.git"),
            "https://***@github.com/org/repo.git",
        )
        self.assertEqual(
            redact_git_url("git@github.com:org/repo.git"),
            "git@github.com:org/repo.git",
        )

    def test_default_workspace_roots_does_not_scan_all_of_home(self) -> None:
        dst_home = self.tmp / "ws-home"
        dst_exec = FakeHostExecutor(HostSpec("dst", False), dst_home)
        roots = self.git_sync.default_workspace_roots(dst_exec)
        self.assertNotIn(str(dst_home), roots)
        self.assertIn(str(dst_home / "workspace"), roots)
        self.assertIn(str(dst_home / "dev"), roots)
        self.assertIn(str(dst_home / "repos"), roots)


class TestAdapters(_IsolatedEnvMixin, unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = Path(tempfile.mkdtemp(prefix="teleport-adapter-test-"))
        self._start_env_isolation()
        self.staging = self.tmp / "staging"
        self.staging.mkdir()

    def tearDown(self) -> None:
        self._stop_env_isolation()
        shutil.rmtree(self.tmp, ignore_errors=True)

    def test_opencode_adapter_capture_restore_and_temp_cleanup(self) -> None:
        exported_payload = json.dumps({"id": "ses_abc123", "messages": [{"role": "user"}]}).encode("utf-8")
        imported_records: list[tuple[str, bytes]] = []

        def src_cmd(argv, cwd, stdin_bytes):
            if argv == ["opencode", "session", "export", "ses_abc123"]:
                return CmdResult(0, exported_payload, b"")
            return None

        def dst_cmd(argv, cwd, stdin_bytes):
            if argv[:4] == ["opencode", "session", "import", "--directory"]:
                mapped = argv[4]
                tmp_file = Path(argv[5])
                imported_records.append((mapped, tmp_file.read_bytes()))
                return CmdResult(0, b"imported\n", b"")
            return None

        src_exec = FakeHostExecutor(HostSpec("src", True), self.tmp / "src-home", cmd_handler=src_cmd)
        dst_exec = FakeHostExecutor(HostSpec("dst", False), self.tmp / "dst-home", cmd_handler=dst_cmd)
        pane = PaneInfo(
            pane_id="@1",
            tab_id="t1",
            title="oc",
            cwd="/src/proj",
            program="opencode",
            provider="opencode",
            native_id="ses_abc123",
        )
        adapter = OpenCodeAdapter()
        self.assertTrue(adapter.matches(pane))
        bundle = adapter.capture(pane, src_exec, self.staging)
        res = adapter.restore(bundle, "/dst/proj", dst_exec)

        self.assertEqual(res.command, ["opencode", "--session", "ses_abc123"])
        self.assertEqual(res.warnings, [])
        self.assertEqual(len(imported_records), 1)
        self.assertEqual(imported_records[0][0], "/dst/proj")
        self.assertEqual(imported_records[0][1], exported_payload)
        cache_dir = self.tmp / "dst-home" / ".cache" / "phux-teleport"
        leftover = list(cache_dir.glob("opencode-import-*.json")) if cache_dir.exists() else []
        self.assertEqual(leftover, [])

    def test_claude_adapter_encode_and_jsonl_cwd_rewrite(self) -> None:
        self.assertEqual(
            encode_claude_project_dir("/home/phall/workspace/no-phux/phux"),
            "-home-phall-workspace-no-phux-phux",
        )
        src_home = self.tmp / "src-home"
        dst_home = self.tmp / "dst-home"
        src_cwd = "/home/alice/workspace/app"
        dst_cwd = "/Users/alice/code/app"
        encoded_src = encode_claude_project_dir(src_cwd)
        transcript = src_home / ".claude" / "projects" / encoded_src / "cl-42.jsonl"
        transcript.parent.mkdir(parents=True)
        lines = [
            json.dumps({"type": "user", "cwd": src_cwd, "text": "hi"}),
            json.dumps({"type": "tool", "cwd": f"{src_cwd}/sub", "text": "ls"}),
            json.dumps({"type": "meta", "cwd": "/other/dir"}),
        ]
        transcript.write_text("\n".join(lines) + "\n", encoding="utf-8")

        src_exec = FakeHostExecutor(HostSpec("src", True), src_home)
        dst_exec = FakeHostExecutor(HostSpec("dst", False), dst_home)
        pane = PaneInfo(
            pane_id="@2",
            tab_id="t1",
            title="claude",
            cwd=src_cwd,
            program="claude",
            provider="claude",
            native_id="cl-42",
        )
        adapter = ClaudeCodeAdapter()
        self.assertTrue(adapter.matches(pane))
        bundle = adapter.capture(pane, src_exec, self.staging)
        res = adapter.restore(bundle, dst_cwd, dst_exec)

        self.assertEqual(res.command, ["claude", "--resume", "cl-42"])
        dst_file = (
            dst_home / ".claude" / "projects" / encode_claude_project_dir(dst_cwd) / "cl-42.jsonl"
        )
        self.assertTrue(dst_file.exists())
        parsed = [json.loads(line) for line in dst_file.read_text(encoding="utf-8").splitlines()]
        self.assertEqual(parsed[0]["cwd"], dst_cwd)
        self.assertEqual(parsed[1]["cwd"], f"{dst_cwd}/sub")
        self.assertEqual(parsed[2]["cwd"], "/other/dir")

    def test_claude_adapter_fallback_search_when_exact_dir_misses(self) -> None:
        src_home = self.tmp / "src-home"
        dst_home = self.tmp / "dst-home"
        other_dir = src_home / ".claude" / "projects" / "-old-path-proj"
        other_dir.mkdir(parents=True)
        (other_dir / "cl-fallback.jsonl").write_text(
            json.dumps({"type": "user", "cwd": "/new/src/proj"}) + "\n", encoding="utf-8"
        )
        src_exec = FakeHostExecutor(HostSpec("src", True), src_home)
        dst_exec = FakeHostExecutor(HostSpec("dst", False), dst_home)
        pane = PaneInfo(
            pane_id="@2b",
            tab_id="t1",
            title="claude",
            cwd="/new/src/proj",
            program="claude",
            provider="claude",
            native_id="cl-fallback",
        )
        adapter = ClaudeCodeAdapter()
        bundle = adapter.capture(pane, src_exec, self.staging)
        res = adapter.restore(bundle, "/dst/proj", dst_exec)
        self.assertEqual(res.command, ["claude", "--resume", "cl-fallback"])
        dst_file = (
            dst_home / ".claude" / "projects" / encode_claude_project_dir("/dst/proj") / "cl-fallback.jsonl"
        )
        self.assertTrue(dst_file.exists())
        self.assertEqual(json.loads(dst_file.read_text(encoding="utf-8"))["cwd"], "/dst/proj")

    def test_codex_adapter_capture_and_restore(self) -> None:
        src_home = self.tmp / "src-home"
        dst_home = self.tmp / "dst-home"
        rel = Path("2027/01/02/rollout-2027-01-02-codex99.jsonl")
        src_file = src_home / ".codex" / "sessions" / rel
        src_file.parent.mkdir(parents=True)
        src_file.write_text(
            json.dumps({"type": "session_meta", "payload": {"cwd": "/src/repo", "id": "codex99"}})
            + "\n",
            encoding="utf-8",
        )

        src_exec = FakeHostExecutor(HostSpec("src", True), src_home)
        dst_exec = FakeHostExecutor(HostSpec("dst", False), dst_home)
        pane = PaneInfo(
            pane_id="@3",
            tab_id="t1",
            title="codex",
            cwd="/src/repo",
            program="codex",
            provider="codex",
            native_id="codex99",
        )
        adapter = CodexAdapter()
        self.assertTrue(adapter.matches(pane))
        bundle = adapter.capture(pane, src_exec, self.staging)
        res = adapter.restore(bundle, "/dst/repo", dst_exec)

        self.assertEqual(res.command, ["codex", "resume", "codex99"])
        dst_file = dst_home / ".codex" / "sessions" / rel
        self.assertTrue(dst_file.exists())
        record = json.loads(dst_file.read_text(encoding="utf-8").strip())
        self.assertEqual(record["payload"]["cwd"], "/dst/repo")

    def test_shell_adapter_scrollback_and_non_shell_warning(self) -> None:
        def src_phux(args):
            if args[:1] == ["snapshot"]:
                return CmdResult(0, b"line 1\nline 2\n", b"")
            return CmdResult(0, b"", b"")

        src_exec = FakeHostExecutor(HostSpec("src", True), self.tmp / "src-home", phux_handler=src_phux)
        dst_exec = FakeHostExecutor(HostSpec("dst", False), self.tmp / "dst-home")
        pane = PaneInfo(
            pane_id="@4",
            tab_id="t1",
            title="editor",
            cwd="/src",
            program="nvim",
        )
        adapter = ShellAdapter()
        bundle = adapter.capture(pane, src_exec, self.staging, include_scrollback=True)
        res = adapter.restore(bundle, "/dst", dst_exec, session_name="dev", pane_index=0)

        self.assertTrue(any("nvim" in w for w in res.warnings))
        saved = self.tmp / "dst-home" / ".local" / "state" / "phux" / "teleport-scrollback" / "dev-0.txt"
        self.assertTrue(saved.exists())
        self.assertEqual(saved.read_text(encoding="utf-8"), "line 1\nline 2\n")
        self.assertTrue(len(res.command) >= 3 and res.command[0] == "sh")

        # Without scrollback, returns empty default-shell command.
        bundle_plain = adapter.capture(
            PaneInfo(pane_id="@5", tab_id="t1", title="sh", cwd="/src", program="zsh"),
            src_exec,
            self.staging,
            include_scrollback=False,
        )
        res_plain = adapter.restore(bundle_plain, "/dst", dst_exec, session_name="dev", pane_index=1)
        self.assertEqual(res_plain.command, [])
        self.assertEqual(res_plain.warnings, [])

    def test_adapter_registry_extension(self) -> None:
        class CustomAdapter(AgentAdapter):
            name = "custom-ai"

            def matches(self, pane: PaneInfo) -> bool:
                return pane.provider == "custom-ai"

            def capture(self, pane, src_exec, staging_dir, *, include_scrollback=True):
                return AgentBundle(self.name, "custom-ai", pane.native_id, pane.cwd)

            def restore(self, bundle, mapped_cwd, dst_exec, *, session_name="session", pane_index=0):
                return RestoreResult(command=["custom-ai", "--resume", bundle.native_id or ""])

        reg = AdapterRegistry()
        reg.register(CustomAdapter())
        pane = PaneInfo("@9", "t1", "c", "/tmp", "custom-ai", provider="custom-ai", native_id="x1")
        self.assertEqual(reg.match(pane).name, "custom-ai")
        plain = PaneInfo("@10", "t1", "s", "/tmp", "zsh")
        self.assertEqual(reg.match(plain).name, "shell")

    def test_validate_native_id_rejects_unsafe_values(self) -> None:
        self.assertEqual(validate_native_id("ses_abc-123.0:host@1"), "ses_abc-123.0:host@1")
        bad_ids = [
            "",
            "../evil",
            "-flag",
            "--option",
            "*",
            "a?b",
            "a[0]",
            "dir/file",
            "dir\\file",
            "a..b",
            ".",
            "..",
            "has space",
            "has\nnewline",
            "a" * 129,
        ]
        src_exec = FakeHostExecutor(HostSpec("src", True), self.tmp / "src-h")
        for bad in bad_ids:
            with self.assertRaises(ValueError, msg=f"expected reject for {bad!r}"):
                validate_native_id(bad)
            for adapter, prov in (
                (OpenCodeAdapter(), "opencode"),
                (ClaudeCodeAdapter(), "claude"),
                (CodexAdapter(), "codex"),
            ):
                pane = PaneInfo("@1", "t1", prov, "/src", prov, provider=prov, native_id=bad)
                with self.assertRaises(ValueError):
                    adapter.capture(pane, src_exec, self.staging)
        self.assertEqual(src_exec.cmd_calls, [])

    def test_jsonl_rewrite_preserves_u2028_inside_json_string(self) -> None:
        line1 = json.dumps(
            {"type": "user", "cwd": "/src/proj", "text": "before\u2028after\u2029end"},
            ensure_ascii=False,
        )
        line2 = json.dumps(
            {"type": "session_meta", "payload": {"cwd": "/src/proj/sub", "note": "x\u2028y"}},
            ensure_ascii=False,
        )
        raw = (line1 + "\n" + line2 + "\n").encode("utf-8")

        out_claude = rewrite_claude_jsonl(raw, "/src/proj", "/dst/proj")
        claude_lines = out_claude[:-1].split(b"\n")
        self.assertEqual(len(claude_lines), 2)
        obj1 = json.loads(claude_lines[0].decode("utf-8"))
        self.assertEqual(obj1["cwd"], "/dst/proj")
        self.assertEqual(obj1["text"], "before\u2028after\u2029end")

        out_codex = rewrite_codex_jsonl(raw, "/src/proj", "/dst/proj")
        codex_lines = out_codex[:-1].split(b"\n")
        self.assertEqual(len(codex_lines), 2)
        obj2 = json.loads(codex_lines[1].decode("utf-8"))
        self.assertEqual(obj2["payload"]["cwd"], "/dst/proj/sub")
        self.assertEqual(obj2["payload"]["note"], "x\u2028y")

        # Also test direct rewrite_jsonl_cwd helper.
        out_direct = rewrite_jsonl_cwd(raw, "/src/proj", "/dst/proj", include_payload_cwd=True)
        self.assertEqual(len(out_direct[:-1].split(b"\n")), 2)

    def test_claude_and_codex_transcript_non_clobber_backup_and_same_host_skip(self) -> None:
        src_home = self.tmp / "src-nc"
        dst_home = self.tmp / "dst-nc"
        src_cwd = "/src/app"
        dst_cwd = "/dst/app"

        # Claude: existing differing destination transcript.
        src_cl = src_home / ".claude" / "projects" / encode_claude_project_dir(src_cwd) / "cl-1.jsonl"
        src_cl.parent.mkdir(parents=True)
        src_cl.write_text(json.dumps({"cwd": src_cwd, "v": "from-src"}) + "\n", encoding="utf-8")

        dst_cl = dst_home / ".claude" / "projects" / encode_claude_project_dir(dst_cwd) / "cl-1.jsonl"
        dst_cl.parent.mkdir(parents=True)
        dst_cl.write_text(json.dumps({"cwd": dst_cwd, "v": "newer-on-dst"}) + "\n", encoding="utf-8")

        src_exec = FakeHostExecutor(HostSpec("src", True), src_home)
        dst_exec = FakeHostExecutor(HostSpec("dst", False), dst_home)
        cl_adapter = ClaudeCodeAdapter()
        cl_pane = PaneInfo("@1", "t1", "claude", src_cwd, "claude", provider="claude", native_id="cl-1")
        cl_bundle = cl_adapter.capture(cl_pane, src_exec, self.staging)

        # Default (replace=False) preserves destination transcript and warns.
        res_keep = cl_adapter.restore(cl_bundle, dst_cwd, dst_exec, replace=False)
        self.assertEqual(res_keep.command, ["claude", "--resume", "cl-1"])
        self.assertTrue(any("kept destination copy" in w for w in res_keep.warnings))
        self.assertIn("newer-on-dst", dst_cl.read_text(encoding="utf-8"))

        # replace=True backs up existing destination transcript before writing.
        res_rep = cl_adapter.restore(cl_bundle, dst_cwd, dst_exec, replace=True)
        self.assertIn("from-src", dst_cl.read_text(encoding="utf-8"))
        backups = list(dst_cl.parent.glob("cl-1.jsonl.teleport-bak-*"))
        self.assertEqual(len(backups), 1)
        self.assertIn("newer-on-dst", backups[0].read_text(encoding="utf-8"))
        self.assertTrue(any("Backed up existing transcript" in w for w in res_rep.warnings))

        # Same-host same-path skips write and adds note.
        res_same = cl_adapter.restore(cl_bundle, src_cwd, src_exec, same_host=True)
        self.assertIn("Same-host transcript kept in place", res_same.notes)

        # Codex: existing differing destination rollout + same-host skip.
        rel = Path("2027/01/02/rollout-cx-1.jsonl")
        src_cx = src_home / ".codex" / "sessions" / rel
        src_cx.parent.mkdir(parents=True)
        src_cx.write_text(json.dumps({"payload": {"cwd": src_cwd, "v": "src-cx"}}) + "\n", encoding="utf-8")
        dst_cx = dst_home / ".codex" / "sessions" / rel
        dst_cx.parent.mkdir(parents=True)
        dst_cx.write_text(json.dumps({"payload": {"cwd": dst_cwd, "v": "dst-cx"}}) + "\n", encoding="utf-8")

        cx_adapter = CodexAdapter()
        cx_pane = PaneInfo("@2", "t1", "codex", src_cwd, "codex", provider="codex", native_id="cx-1")
        cx_bundle = cx_adapter.capture(cx_pane, src_exec, self.staging)

        cx_keep = cx_adapter.restore(cx_bundle, dst_cwd, dst_exec, replace=False)
        self.assertTrue(any("kept destination copy" in w for w in cx_keep.warnings))
        self.assertIn("dst-cx", dst_cx.read_text(encoding="utf-8"))

        cx_rep = cx_adapter.restore(cx_bundle, dst_cwd, dst_exec, replace=True)
        self.assertIn("src-cx", dst_cx.read_text(encoding="utf-8"))
        cx_backups = list(dst_cx.parent.glob("rollout-cx-1.jsonl.teleport-bak-*"))
        self.assertEqual(len(cx_backups), 1)
        self.assertIn("dst-cx", cx_backups[0].read_text(encoding="utf-8"))
        self.assertTrue(any("Backed up existing transcript" in w for w in cx_rep.warnings))

        cx_same = cx_adapter.restore(cx_bundle, src_cwd, src_exec, same_host=True)
        self.assertIn("Same-host transcript kept in place", cx_same.notes)

    def test_opencode_adapter_already_exists_warning(self) -> None:
        def src_cmd(argv, cwd, stdin_bytes):
            if argv == ["opencode", "session", "export", "ses_exists"]:
                return CmdResult(0, b'{"id":"ses_exists"}', b"")
            return None

        def dst_cmd(argv, cwd, stdin_bytes):
            if argv[:3] == ["opencode", "session", "import"]:
                return CmdResult(1, b"", b"HTTP 409: session already exists")
            return None

        src_exec = FakeHostExecutor(HostSpec("src", True), self.tmp / "oc-s", cmd_handler=src_cmd)
        dst_exec = FakeHostExecutor(HostSpec("dst", False), self.tmp / "oc-d", cmd_handler=dst_cmd)
        adapter = OpenCodeAdapter()
        pane = PaneInfo("@1", "t1", "oc", "/src", "opencode", provider="opencode", native_id="ses_exists")
        bundle = adapter.capture(pane, src_exec, self.staging)
        res = adapter.restore(bundle, "/dst", dst_exec)
        self.assertFalse(res.failed)
        self.assertEqual(res.command, ["opencode", "--session", "ses_exists"])
        self.assertTrue(any("already exists on target" in w for w in res.warnings))

    def test_shell_adapter_respects_xdg_state_home(self) -> None:
        xdg_dir = self.tmp / "custom-xdg-state"
        with mock.patch.dict(os.environ, {"XDG_STATE_HOME": str(xdg_dir)}):
            dst_exec = LocalExecutor(HostSpec("dst", True))
            staged = self.staging / "sb.txt"
            staged.write_bytes(b"hello scrollback\n")
            bundle = AgentBundle("shell", None, None, "/src", payload_path=str(staged))
            res = ShellAdapter().restore(bundle, "/dst", dst_exec, session_name="s1", pane_index=0)
            expected = xdg_dir / "phux" / "teleport-scrollback" / "s1-0.txt"
            self.assertTrue(expected.exists())
            self.assertEqual(expected.read_bytes(), b"hello scrollback\n")
            self.assertTrue(any(str(expected) in n for n in res.notes))


class TestEngine(_IsolatedEnvMixin, unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = Path(tempfile.mkdtemp(prefix="teleport-engine-test-"))
        self._start_env_isolation()
        self.src_home = self.tmp / "src-home"
        self.dst_home = self.tmp / "dst-home"
        (self.src_home / "notes").mkdir(parents=True)
        self.hosts = {
            "gcp-dev": HostSpec(name="gcp-dev", local=True),
            "macbook": HostSpec(name="macbook", local=False, ssh="phall@macbook"),
        }

    def tearDown(self) -> None:
        self._stop_env_isolation()
        shutil.rmtree(self.tmp, ignore_errors=True)

    def _build_engine(
        self,
        *,
        ls_blocks: list[dict],
        agents: list[dict],
        target_existing_sessions: list[str] | None = None,
        fail_on_target_spawn: bool = False,
    ) -> tuple[TeleportEngine, FakeHostExecutor, FakeHostExecutor]:
        next_id = [100]

        def src_phux(args: list[str]) -> CmdResult:
            if args[:2] == ["ls", "work"]:
                return CmdResult(
                    0,
                    json.dumps(
                        {
                            "schema_version": 5,
                            "sessions": [{"name": "work", "key": "sess-k1"}],
                            "blocks": ls_blocks,
                        }
                    ).encode("utf-8"),
                    b"",
                )
            if args[:3] == ["agent", "list", "--json"]:
                return CmdResult(
                    0, json.dumps({"schema_version": 1, "agents": agents}).encode("utf-8"), b""
                )
            if args[:1] == ["snapshot"]:
                return CmdResult(0, b"", b"")
            if args[:2] == ["kill", "--yes"]:
                return CmdResult(0, b"{}", b"")
            return CmdResult(1, b"", f"unexpected src phux: {args}".encode("utf-8"))

        def dst_phux(args: list[str]) -> CmdResult:
            if args == ["ls", "--json"]:
                sessions = [{"name": n} for n in (target_existing_sessions or [])]
                return CmdResult(0, json.dumps({"sessions": sessions}).encode("utf-8"), b"")
            if args[:1] in (["new"], ["spawn"]):
                if fail_on_target_spawn and args[:1] == ["spawn"]:
                    return CmdResult(1, b"", b"spawn exploded")
                tid = next_id[0]
                next_id[0] += 1
                return CmdResult(
                    0,
                    json.dumps({"terminal_id": tid, "block": {"at": f"@{tid}"}}).encode("utf-8"),
                    b"",
                )
            if args[:1] == ["rename"]:
                return CmdResult(0, b"{}", b"")
            if args[:2] == ["kill", "--yes"]:
                return CmdResult(0, b"{}", b"")
            return CmdResult(1, b"", f"unexpected dst phux: {args}".encode("utf-8"))

        src_exec = FakeHostExecutor(self.hosts["gcp-dev"], self.src_home, phux_handler=src_phux)
        dst_exec = FakeHostExecutor(self.hosts["macbook"], self.dst_home, phux_handler=dst_phux)

        def factory(spec: HostSpec) -> HostExecutor:
            return src_exec if spec.name == "gcp-dev" else dst_exec

        engine = TeleportEngine(
            path_map=PathMapStore(self.tmp / "state"),
            executor_factory=factory,
            hosts_override=("gcp-dev", self.hosts),
        )
        return engine, src_exec, dst_exec

    def test_busy_working_guard_and_force(self) -> None:
        blocks = [
            {
                "at": "@10",
                "creator": "phux.terminal",
                "session": "sess-k1",
                "title": "coder",
                "directory": str(self.src_home / "notes"),
                "program": "claude",
                "activity": "working",
                "place": {"kind": "tab", "tab": "tab-a"},
            }
        ]
        agents = [
            {
                "terminal": "@10",
                "session": "work",
                "state": "working",
                "agent": {"id": "claude", "label": "coder", "kind": "claude"},
                "agent_session": None,
            }
        ]
        engine, _src, _dst = self._build_engine(ls_blocks=blocks, agents=agents)

        with self.assertRaises(TeleportBusyError) as ctx:
            engine.run(TeleportRequest(session="work", target_host="macbook"))
        self.assertIn("@10", str(ctx.exception))

        res = engine.run(TeleportRequest(session="work", target_host="macbook", force=True))
        self.assertTrue(res.ok)
        self.assertTrue(any("state=working" in w for w in res.warnings))

    def test_multitab_multipane_reconstruction_and_titles(self) -> None:
        cwd = str(self.src_home / "notes")
        blocks = [
            {
                "at": "@1",
                "creator": "phux.terminal",
                "session": "sess-k1",
                "title": "shell-1",
                "directory": cwd,
                "program": "zsh",
                "activity": "idle",
                "place": {"kind": "tab", "tab": "tab-1"},
            },
            {
                "at": "@2",
                "creator": "phux.terminal",
                "session": "sess-k1",
                "title": "shell-2",
                "directory": cwd,
                "program": "zsh",
                "activity": "idle",
                "place": {"kind": "tab", "tab": "tab-1"},
            },
            {
                "at": "@99",
                "creator": "phux.agent",
                "flavor": "session",
                "session": "sess-k1",
                "place": {"kind": "detached"},
            },
            {
                "at": "@3",
                "creator": "phux.terminal",
                "session": "sess-k1",
                "title": "logs-1",
                "directory": cwd,
                "program": "zsh",
                "activity": "idle",
                "place": {"kind": "tab", "tab": "tab-2"},
            },
            {
                "at": "@4",
                "creator": "phux.terminal",
                "session": "sess-k1",
                "title": "logs-2",
                "directory": cwd,
                "program": "zsh",
                "activity": "idle",
                "place": {"kind": "tab", "tab": "tab-2"},
            },
        ]
        engine, _src, dst = self._build_engine(ls_blocks=blocks, agents=[])
        res = engine.run(
            TeleportRequest(session="work", target_host="macbook", include_scrollback=False)
        )
        self.assertEqual(len(res.panes), 4)
        expected_cwd = str(self.dst_home / "notes")
        self.assertIn(["new", "--json", "-s", "work", "-c", expected_cwd], dst.phux_calls)
        self.assertIn(
            ["spawn", "--target", "@100", "--split", "vertical", "-c", expected_cwd, "--json"],
            dst.phux_calls,
        )
        self.assertIn(
            ["spawn", "--session", "work", "-c", expected_cwd, "--json"],
            dst.phux_calls,
        )
        self.assertIn(
            ["spawn", "--target", "@102", "--split", "vertical", "-c", expected_cwd, "--json"],
            dst.phux_calls,
        )
        self.assertIn(["rename", "--", "@100", "shell-1"], dst.phux_calls)
        self.assertIn(["rename", "--", "@103", "logs-2"], dst.phux_calls)

    def test_default_pane_titles_are_not_frozen_with_rename(self) -> None:
        cwd = str(self.src_home / "notes")
        blocks = [
            {
                "at": "@1",
                "creator": "phux.terminal",
                "session": "sess-k1",
                "title": "shell",
                "directory": cwd,
                "program": "zsh",
                "activity": "idle",
                "place": {"kind": "tab", "tab": "tab-1"},
            },
            {
                "at": "@2",
                "creator": "phux.terminal",
                "session": "sess-k1",
                "title": "",
                "directory": cwd,
                "program": "zsh",
                "activity": "idle",
                "place": {"kind": "tab", "tab": "tab-1"},
            },
            {
                "at": "@3",
                "creator": "phux.terminal",
                "session": "sess-k1",
                "title": "custom-pane",
                "directory": cwd,
                "program": "zsh",
                "activity": "idle",
                "place": {"kind": "tab", "tab": "tab-1"},
            },
        ]
        engine, _src, dst = self._build_engine(ls_blocks=blocks, agents=[])
        engine.run(TeleportRequest(session="work", target_host="macbook", include_scrollback=False))
        rename_calls = [c for c in dst.phux_calls if c[:1] == ["rename"]]
        self.assertEqual(rename_calls, [["rename", "--", "@102", "custom-pane"]])

    def test_session_name_collision_disambiguation(self) -> None:
        self.assertEqual(choose_session_name("work", set()), "work")
        self.assertEqual(choose_session_name("work", {"work"}), "work-teleported")
        self.assertEqual(
            choose_session_name("work", {"work", "work-teleported"}), "work-2"
        )
        self.assertEqual(
            choose_session_name("work", {"work", "work-teleported", "work-2"}), "work-3"
        )

        blocks = [
            {
                "at": "@1",
                "creator": "phux.terminal",
                "session": "sess-k1",
                "title": "sh",
                "directory": str(self.src_home / "notes"),
                "program": "zsh",
                "activity": "idle",
                "place": {"kind": "tab", "tab": "tab-1"},
            }
        ]
        engine, _src, _dst = self._build_engine(
            ls_blocks=blocks, agents=[], target_existing_sessions=["work"]
        )
        res = engine.run(TeleportRequest(session="work", target_host="macbook"))
        self.assertEqual(res.target_session, "work-teleported")
        self.assertTrue(any("work-teleported" in w for w in res.warnings))

    def test_move_kills_source_only_on_success(self) -> None:
        blocks = [
            {
                "at": "@1",
                "creator": "phux.terminal",
                "session": "sess-k1",
                "title": "p1",
                "directory": str(self.src_home / "notes"),
                "program": "zsh",
                "activity": "idle",
                "place": {"kind": "tab", "tab": "tab-1"},
            },
            {
                "at": "@2",
                "creator": "phux.terminal",
                "session": "sess-k1",
                "title": "p2",
                "directory": str(self.src_home / "notes"),
                "program": "zsh",
                "activity": "idle",
                "place": {"kind": "tab", "tab": "tab-1"},
            },
        ]
        # Failure during spawn must NOT kill source session.
        engine_fail, src_fail, _dst_fail = self._build_engine(
            ls_blocks=blocks, agents=[], fail_on_target_spawn=True
        )
        with self.assertRaises(TeleportError):
            engine_fail.run(TeleportRequest(session="work", target_host="macbook", move=True))
        self.assertEqual([c for c in src_fail.phux_calls if c[:1] == ["kill"]], [])

        # Success with move=True DOES kill source session by key (`^sess-k1`) with `--`.
        engine_ok, src_ok, _dst_ok = self._build_engine(ls_blocks=blocks, agents=[])
        res = engine_ok.run(TeleportRequest(session="work", target_host="macbook", move=True))
        self.assertTrue(res.moved)
        self.assertIn(["kill", "--yes", "--", "^sess-k1"], src_ok.phux_calls)

    def test_move_refused_when_incomplete_unless_forced(self) -> None:
        cwd = str(self.src_home / "notes")
        # Case 1: skipped detached/non-terminal block prevents --move.
        blocks_skipped = [
            {
                "at": "@1",
                "creator": "phux.terminal",
                "session": "sess-k1",
                "title": "p1",
                "directory": cwd,
                "program": "zsh",
                "activity": "idle",
                "place": {"kind": "tab", "tab": "tab-1"},
            },
            {
                "at": "@99",
                "creator": "phux.agent",
                "session": "sess-k1",
                "place": {"kind": "detached"},
            },
        ]
        engine_s, src_s, _dst_s = self._build_engine(ls_blocks=blocks_skipped, agents=[])
        res_s = engine_s.run(TeleportRequest(session="work", target_host="macbook", move=True))
        self.assertFalse(res_s.moved)
        self.assertEqual([c for c in src_s.phux_calls if c[:1] == ["kill"]], [])
        self.assertTrue(any("Preserved source session" in w for w in res_s.warnings))

        # With --force, move proceeds even with skipped block.
        res_sf = engine_s.run(
            TeleportRequest(session="work", target_host="macbook", move=True, force=True)
        )
        self.assertTrue(res_sf.moved)
        self.assertIn(["kill", "--yes", "--", "^sess-k1"], src_s.phux_calls)

        # Case 2: non-shell program replaced with shell prevents --move.
        blocks_nvim = [
            {
                "at": "@1",
                "creator": "phux.terminal",
                "session": "sess-k1",
                "title": "editor",
                "directory": cwd,
                "program": "nvim",
                "activity": "idle",
                "place": {"kind": "tab", "tab": "tab-1"},
            }
        ]
        engine_n, src_n, _dst_n = self._build_engine(ls_blocks=blocks_nvim, agents=[])
        res_n = engine_n.run(TeleportRequest(session="work", target_host="macbook", move=True))
        self.assertFalse(res_n.moved)
        self.assertEqual([c for c in src_n.phux_calls if c[:1] == ["kill"]], [])
        self.assertTrue(any("Preserved source session" in w for w in res_n.warnings))

        # Case 3: adapter failure (missing Claude transcript) prevents --move.
        blocks_claude = [
            {
                "at": "@2",
                "creator": "phux.terminal",
                "session": "sess-k1",
                "title": "claude",
                "directory": cwd,
                "program": "claude",
                "activity": "idle",
                "place": {"kind": "tab", "tab": "tab-1"},
            }
        ]
        agents_claude = [
            {
                "terminal": "@2",
                "session": "work",
                "state": "idle",
                "agent": {"id": "claude"},
                "agent_session": {"provider": "claude", "native_id": "missing-id"},
            }
        ]
        engine_c, src_c, _dst_c = self._build_engine(ls_blocks=blocks_claude, agents=agents_claude)
        res_c = engine_c.run(TeleportRequest(session="work", target_host="macbook", move=True))
        self.assertFalse(res_c.moved)
        self.assertEqual([c for c in src_c.phux_calls if c[:1] == ["kill"]], [])
        self.assertTrue(any("Preserved source session" in w for w in res_c.warnings))

    def test_move_rechecks_busy_agents_before_killing_source(self) -> None:
        cwd = str(self.src_home / "notes")
        ls_calls = [0]

        def src_phux(args):
            if args[:2] == ["ls", "work"]:
                ls_calls[0] += 1
                state = "idle" if ls_calls[0] == 1 else "working"
                return CmdResult(
                    0,
                    json.dumps(
                        {
                            "schema_version": 5,
                            "sessions": [{"name": "work", "key": "sess-k1"}],
                            "blocks": [
                                {
                                    "at": "@1",
                                    "creator": "phux.terminal",
                                    "session": "sess-k1",
                                    "title": "p1",
                                    "directory": cwd,
                                    "program": "zsh",
                                    "activity": state,
                                    "place": {"kind": "tab", "tab": "tab-1"},
                                }
                            ],
                        }
                    ).encode("utf-8"),
                    b"",
                )
            if args[:3] == ["agent", "list", "--json"]:
                return CmdResult(0, b'{"schema_version":1,"agents":[]}', b"")
            if args[:1] == ["snapshot"]:
                return CmdResult(0, b"", b"")
            if args[:2] == ["kill", "--yes"]:
                return CmdResult(0, b"{}", b"")
            return CmdResult(1, b"", b"unexpected")

        def dst_phux(args):
            if args == ["ls", "--json"]:
                return CmdResult(0, b'{"sessions":[]}', b"")
            if args[:1] in (["new"], ["spawn"]):
                return CmdResult(0, b'{"terminal_id":100,"block":{"at":"@100"}}', b"")
            if args[:1] == ["rename"]:
                return CmdResult(0, b"{}", b"")
            return CmdResult(1, b"", b"unexpected")

        src_exec = FakeHostExecutor(self.hosts["gcp-dev"], self.src_home, phux_handler=src_phux)
        dst_exec = FakeHostExecutor(self.hosts["macbook"], self.dst_home, phux_handler=dst_phux)
        engine = TeleportEngine(
            path_map=PathMapStore(self.tmp / "state"),
            executor_factory=lambda spec: src_exec if spec.name == "gcp-dev" else dst_exec,
            hosts_override=("gcp-dev", self.hosts),
        )
        res = engine.run(TeleportRequest(session="work", target_host="macbook", move=True))
        self.assertFalse(res.moved)
        self.assertEqual([c for c in src_exec.phux_calls if c[:1] == ["kill"]], [])
        self.assertTrue(any("became working" in w for w in res.warnings))

    def test_replace_stages_temp_session_and_preserves_original_on_failure(self) -> None:
        cwd = str(self.src_home / "notes")
        blocks = [
            {
                "at": "@1",
                "creator": "phux.terminal",
                "session": "sess-k1",
                "title": "p1",
                "directory": cwd,
                "program": "zsh",
                "activity": "idle",
                "place": {"kind": "tab", "tab": "tab-1"},
            },
            {
                "at": "@2",
                "creator": "phux.terminal",
                "session": "sess-k1",
                "title": "p2",
                "directory": cwd,
                "program": "zsh",
                "activity": "idle",
                "place": {"kind": "tab", "tab": "tab-1"},
            },
        ]
        # Failure during second pane spawn must clean up temp session and NEVER kill "work".
        engine_fail, _src_f, dst_f = self._build_engine(
            ls_blocks=blocks,
            agents=[],
            target_existing_sessions=["work"],
            fail_on_target_spawn=True,
        )
        with self.assertRaises(TeleportError):
            engine_fail.run(
                TeleportRequest(session="work", target_host="macbook", replace=True)
            )
        new_call = next(c for c in dst_f.phux_calls if c[:1] == ["new"])
        tmp_name = new_call[new_call.index("-s") + 1]
        self.assertTrue(tmp_name.startswith("work-teleport-tmp-"))
        self.assertNotIn(["kill", "--yes", "--", "work"], dst_f.phux_calls)
        self.assertIn(["kill", "--yes", "--", tmp_name], dst_f.phux_calls)

        # Success: creates temp session first, then kills "work", then renames temp -> "work".
        engine_ok, _src_o, dst_o = self._build_engine(
            ls_blocks=blocks,
            agents=[],
            target_existing_sessions=["work"],
        )
        res = engine_ok.run(
            TeleportRequest(session="work", target_host="macbook", replace=True)
        )
        self.assertEqual(res.target_session, "work")
        new_call_ok = next(c for c in dst_o.phux_calls if c[:1] == ["new"])
        tmp_ok = new_call_ok[new_call_ok.index("-s") + 1]
        self.assertTrue(tmp_ok.startswith("work-teleport-tmp-"))
        kill_idx = dst_o.phux_calls.index(["kill", "--yes", "--", "work"])
        ren_idx = dst_o.phux_calls.index(["rename", "--", tmp_ok, "work"])
        spawn_idx = next(i for i, c in enumerate(dst_o.phux_calls) if c[:1] == ["spawn"])
        self.assertLess(spawn_idx, kill_idx)
        self.assertLess(kill_idx, ren_idx)

    def test_same_host_detected_via_host_identity_for_ssh_alias(self) -> None:
        status_payload = json.dumps(
            {"host": "gcp-dev", "socket": "/run/user/1001/phux/phux2.sock"}
        ).encode("utf-8")

        def same_status(args):
            if args == ["status", "--json"]:
                return CmdResult(0, status_payload, b"")
            return CmdResult(0, b"{}", b"")

        src_exec = FakeHostExecutor(
            HostSpec("gcp-dev", local=True), self.src_home, phux_handler=same_status
        )
        dst_exec = FakeHostExecutor(
            HostSpec("user@thisbox", local=False, ssh="user@thisbox"),
            self.dst_home,
            phux_handler=same_status,
        )
        self.assertEqual(host_identity(src_exec), host_identity(dst_exec))

        engine = TeleportEngine(
            path_map=PathMapStore(self.tmp / "state"),
            executor_factory=lambda spec: src_exec if spec.local else dst_exec,
            hosts_override=("gcp-dev", {"gcp-dev": HostSpec("gcp-dev", local=True)}),
        )
        with self.assertRaises(TeleportError) as ctx:
            engine.run(
                TeleportRequest(
                    session="work",
                    source_host="gcp-dev",
                    source_local=True,
                    target_host="user@thisbox",
                    target_local=False,
                    move=True,
                )
            )
        self.assertIn("same host", str(ctx.exception))

    def test_dry_run_does_not_mutate_target(self) -> None:
        blocks = [
            {
                "at": "@1",
                "creator": "phux.terminal",
                "session": "sess-k1",
                "title": "p1",
                "directory": str(self.src_home / "notes"),
                "program": "zsh",
                "activity": "idle",
                "place": {"kind": "tab", "tab": "tab-1"},
            }
        ]
        engine, src, dst = self._build_engine(ls_blocks=blocks, agents=[])
        res = engine.run(
            TeleportRequest(session="work", target_host="macbook", move=True, dry_run=True)
        )
        self.assertTrue(res.dry_run)
        self.assertFalse(res.moved)
        self.assertEqual([c for c in dst.phux_calls if c[0] in ("new", "spawn", "kill")], [])
        self.assertNotIn(["kill", "--yes", "work"], src.phux_calls)
        self.assertTrue(res.to_dict()["dry_run"])

    def test_same_host_guard_allows_local_rename_clone(self) -> None:
        blocks = [
            {
                "at": "@1",
                "creator": "phux.terminal",
                "session": "sess-k1",
                "title": "p1",
                "directory": str(self.src_home / "notes"),
                "program": "zsh",
                "activity": "idle",
                "place": {"kind": "tab", "tab": "tab-1"},
            }
        ]
        engine, _src, _dst = self._build_engine(ls_blocks=blocks, agents=[])
        with self.assertRaises(TeleportError):
            engine.run(
                TeleportRequest(
                    session="work",
                    source_host="gcp-dev",
                    source_local=True,
                    target_host="gcp-dev",
                    target_local=True,
                )
            )
        plan = engine.plan(
            TeleportRequest(
                session="work",
                source_host="gcp-dev",
                source_local=True,
                target_host="gcp-dev",
                target_local=True,
                target_session="work-copy",
            )
        )
        self.assertEqual(plan.target_session, "work-copy")


class TestProtocolAndCli(_IsolatedEnvMixin, unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = Path(tempfile.mkdtemp(prefix="teleport-proto-test-"))
        self._start_env_isolation()
        self.state_dir = self.tmp / "state"
        self.state_dir.mkdir()
        self.fake_phux = self._create_fake_phux_bin()

    def tearDown(self) -> None:
        self._stop_env_isolation()
        shutil.rmtree(self.tmp, ignore_errors=True)

    def _create_fake_phux_bin(self) -> Path:
        """Create a real executable fake `phux` CLI to test scripts/run.sh end-to-end."""
        cwd_dir = self.tmp / "session-cwd"
        cwd_dir.mkdir()
        script = self.tmp / "fake-phux"
        script.write_text(
            f"""#!{sys.executable}
import json, sys

args = sys.argv[1:]
if args == ["host", "ls", "--json"]:
    print(json.dumps({{
        "schema_version": 1,
        "local": {{"name": "box-a"}},
        "hosts": [
            {{"name": "box-b", "role": "remote", "endpoint": "ssh://box-b", "ssh": "box-b"}}
        ],
    }}))
elif args == ["ls", "demo", "--json"]:
    print(json.dumps({{
        "schema_version": 5,
        "sessions": [{{"name": "demo", "key": "k-demo"}}],
        "blocks": [{{
            "at": "@7",
            "creator": "phux.terminal",
            "session": "k-demo",
            "title": "main",
            "directory": {str(cwd_dir)!r},
            "program": "zsh",
            "activity": "idle",
            "place": {{"kind": "tab", "tab": "t-1"}}
        }}]
    }}))
elif args == ["ls", "--json"]:
    print(json.dumps({{"schema_version": 5, "sessions": []}}))
elif args == ["agent", "list", "--json"]:
    print(json.dumps({{"schema_version": 1, "agents": []}}))
elif args and args[0] == "snapshot":
    print("fake scrollback")
elif args and args[0] in ("new", "spawn"):
    print(json.dumps({{"terminal_id": 42, "block": {{"at": "@42"}}}}))
elif args and args[0] == "rename":
    print(json.dumps({{"ok": True}}))
else:
    sys.stderr.write("unexpected args: " + str(args) + "\\n")
    sys.exit(1)
""",
            encoding="utf-8",
        )
        script.chmod(script.stat().st_mode | stat.S_IXUSR)
        return script

    def _run_talk_subprocess(self, hello: dict, pick_response: dict | None = None) -> tuple[int, list[dict], str]:
        env = os.environ.copy()
        env["PHUX_BIN"] = str(self.fake_phux)
        env["PHUX_PLUGIN_STATE"] = str(self.state_dir)
        env["PHUX_PLUGIN_ROOT"] = str(PLUGIN_ROOT)
        frames: list[dict] = []
        with subprocess.Popen(
            ["sh", str(SCRIPTS_DIR / "run.sh"), "talk"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            env=env,
        ) as proc:
            assert proc.stdin is not None and proc.stdout is not None and proc.stderr is not None
            proc.stdin.write(json.dumps(hello) + "\n")
            proc.stdin.flush()

            expected_id = 1
            while True:
                line = _readline_with_timeout(proc.stdout, timeout=10.0)
                if not line:
                    break
                frame = json.loads(line)
                frames.append(frame)
                if frame.get("type") == "complete":
                    break
                if frame.get("type") == "request":
                    self.assertEqual(frame.get("id"), expected_id)
                    expected_id += 1
                    effect = frame["effect"]["effect"]
                    if effect == "pick":
                        reply = {
                            "type": "reply",
                            "id": frame["id"],
                            "result": pick_response
                            or {"status": "success", "value": {"kind": "pick", "id": "box-a"}},
                        }
                    elif effect == "notify":
                        reply = {
                            "type": "reply",
                            "id": frame["id"],
                            "result": {"status": "success", "value": {"kind": "notified"}},
                        }
                    else:
                        raise AssertionError(f"unexpected effect: {effect}")
                    proc.stdin.write(json.dumps(reply) + "\n")
                    proc.stdin.flush()
            proc.stdin.close()
            stderr = proc.stderr.read()
            code = proc.wait(timeout=15)
        return code, frames, stderr

    def test_stdio_v1_session_drop_roundtrip(self) -> None:
        # Local clone via session-drop (same host + distinct target_session exercises full run.sh path).
        hello = {
            "type": "hello",
            "protocol": "stdio-v1",
            "capabilities": ["client.pick", "client.notify"],
            "state_path": str(self.state_dir),
            "context": {
                "target": {"session_name": "demo", "host": "box-a"},
                "input": {
                    "source_session": "demo",
                    "source_host": "box-a",
                    "source_local": True,
                    "target_host": "box-a",
                    "target_local": True,
                    "target_session": "demo-teleported",
                },
            },
        }
        code, frames, stderr = self._run_talk_subprocess(hello)
        self.assertEqual(code, 0, stderr)
        effects = [f["effect"]["effect"] for f in frames if f.get("type") == "request"]
        self.assertNotIn("pick", effects)
        self.assertIn("notify", effects)
        self.assertEqual(frames[-1]["type"], "complete")
        self.assertIn("demo-teleported", frames[-1]["message"])

    def test_stdio_v1_palette_mode_pick_notify_complete(self) -> None:
        # In-process palette test with fake engine so we can pick remote "box-b".
        hosts = {
            "box-a": HostSpec("box-a", local=True),
            "box-b": HostSpec("box-b", local=False, ssh="user@box-b"),
        }
        out_frames: list[dict] = []

        class StubEngine:
            def run(self, req: TeleportRequest, progress=None):
                if progress:
                    progress("Syncing repo…")
                from engine import TeleportResult

                return TeleportResult(
                    ok=True,
                    source_host=req.source_host,
                    target_host=req.target_host,
                    source_session=req.session,
                    target_session=req.target_session or req.session,
                )

        # Simulate interactive line-by-line stdio pipe using os.pipe.
        hello = {
            "type": "hello",
            "protocol": "stdio-v1",
            "capabilities": ["client.pick", "client.notify"],
            "state_path": str(self.state_dir),
            "context": {"target": {"session_name": "demo", "host": "box-a"}, "input": {}},
        }
        replies = [
            {"type": "reply", "id": 1, "result": {"status": "success", "value": {"kind": "pick", "id": "box-b"}}},
            {"type": "reply", "id": 2, "result": {"status": "success", "value": {"kind": "notified"}}},
            {"type": "reply", "id": 3, "result": {"status": "success", "value": {"kind": "notified"}}},
        ]
        stdin = io.StringIO("\n".join([json.dumps(hello), *(json.dumps(r) for r in replies)]) + "\n")
        stdout = io.StringIO()
        stderr = io.StringIO()
        rc = teleport_mod.run_talk(
            stdin=stdin,
            stdout=stdout,
            stderr=stderr,
            engine_factory=lambda _state: StubEngine(),
            discover_fn=lambda: ("box-a", hosts),
        )
        self.assertEqual(rc, 0, stderr.getvalue())
        out_frames = [json.loads(line) for line in stdout.getvalue().splitlines()]
        self.assertEqual(out_frames[0]["effect"]["effect"], "pick")
        self.assertEqual(out_frames[0]["effect"]["items"][0]["id"], "box-b")
        self.assertEqual(out_frames[1]["effect"]["effect"], "notify")
        self.assertEqual(out_frames[2]["effect"]["effect"], "notify")
        self.assertEqual(out_frames[3]["type"], "complete")
        self.assertIn("box-b", out_frames[3]["message"])

    def test_stdio_v1_palette_cancel(self) -> None:
        hello = {
            "type": "hello",
            "protocol": "stdio-v1",
            "capabilities": ["client.pick", "client.notify"],
            "state_path": str(self.state_dir),
            "context": {"target": {"session_name": "demo", "host": "box-a"}, "input": {}},
        }
        code, frames, stderr = self._run_talk_subprocess(
            hello, pick_response={"status": "cancelled", "reason": "user dismissed"}
        )
        self.assertEqual(code, 0, stderr)
        self.assertEqual(frames[0]["effect"]["effect"], "pick")
        self.assertEqual(frames[-1], {"type": "complete", "message": "Teleport cancelled"})

    def test_legacy_cli_mode_via_env_context(self) -> None:
        env = os.environ.copy()
        env["PHUX_BIN"] = str(self.fake_phux)
        env["PHUX_PLUGIN_STATE"] = str(self.state_dir)
        env["PHUX_PLUGIN_ROOT"] = str(PLUGIN_ROOT)
        env["PHUX_ACTION_CONTEXT"] = json.dumps(
            {
                "target": {"session_name": "demo", "host": "box-a"},
                "input": {
                    "target_host": "box-a",
                    "target_local": True,
                    "target_session": "demo-cli-copy",
                    "dry_run": True,
                },
            }
        )
        proc = subprocess.run(
            ["sh", str(SCRIPTS_DIR / "run.sh"), "cli"],
            env=env,
            capture_output=True,
            text=True,
            timeout=15,
            check=False,
        )
        self.assertEqual(proc.returncode, 0, proc.stderr)
        payload = json.loads(proc.stdout)
        self.assertTrue(payload["ok"])
        self.assertTrue(payload["dry_run"])
        self.assertEqual(payload["target_session"], "demo-cli-copy")

    def test_stdio_v1_error_sends_error_notify_and_exits_nonzero(self) -> None:
        hello = {
            "type": "hello",
            "protocol": "stdio-v1",
            "capabilities": ["client.pick", "client.notify"],
            "state_path": str(self.state_dir),
            "context": {
                "target": {"session_name": "demo", "host": "box-a"},
                "input": {
                    "source_session": "demo",
                    "source_host": "box-a",
                    "source_local": True,
                    "target_host": "box-a",
                    "target_local": True,
                },
            },
        }
        code, frames, stderr = self._run_talk_subprocess(hello)
        self.assertEqual(code, 1)
        self.assertIn("same host", stderr)
        error_notifies = [
            f
            for f in frames
            if f.get("type") == "request"
            and f["effect"]["effect"] == "notify"
            and f["effect"]["error"] is True
        ]
        self.assertEqual(len(error_notifies), 1)

    def test_path_map_persistence_and_host_resolution(self) -> None:
        from hosts import resolve_host

        store = PathMapStore(self.state_dir / "pm")
        store.set_path("box-a", "/src/a", "box-b", "/dst/a")
        store.set_remote("box-b", "github.com/org/repo", "/dst/repo")
        store.save()

        reloaded = PathMapStore(self.state_dir / "pm")
        self.assertEqual(reloaded.get_path("box-a", "/src/a", "box-b"), "/dst/a")
        self.assertEqual(reloaded.get_remote("box-b", "github.com/org/repo"), "/dst/repo")

        hosts = {
            "box-a": HostSpec("box-a", local=True),
            "box-b": HostSpec("box-b", local=False, endpoint="ssh://alice@10.0.0.2:2222"),
        }
        self.assertTrue(resolve_host("", False, "box-a", hosts).local)
        self.assertTrue(resolve_host("local", False, "box-a", hosts).local)
        spec_b = resolve_host("box-b", False, "box-a", hosts)
        self.assertEqual(spec_b.ssh_target(), "alice@10.0.0.2")
        self.assertEqual(spec_b.ssh_port(), 2222)
        raw = resolve_host("bob@example.com", False, "box-a", hosts)
        self.assertFalse(raw.local)
        self.assertEqual(raw.ssh_target(), "bob@example.com")

    def test_direct_cli_flags(self) -> None:
        env = os.environ.copy()
        env["PHUX_BIN"] = str(self.fake_phux)
        env["PHUX_PLUGIN_STATE"] = str(self.state_dir)
        proc = subprocess.run(
            [
                sys.executable,
                str(SCRIPTS_DIR / "teleport.py"),
                "--session",
                "demo",
                "--from",
                "local",
                "--to",
                "local",
                "--target-session",
                "demo-direct",
                "--dry-run",
                "--json",
            ],
            env=env,
            capture_output=True,
            text=True,
            timeout=15,
            check=False,
        )
        self.assertEqual(proc.returncode, 0, proc.stderr)
        payload = json.loads(proc.stdout)
        self.assertTrue(payload["ok"])
        self.assertEqual(payload["target_session"], "demo-direct")

    def test_ssh_option_injection_rejected_and_sh_s_quoting_safe(self) -> None:
        for bad in (
            "",
            "-oProxyCommand=id",
            "--option",
            "user@host extra",
            "user@host\nid",
            "user@host\x00",
        ):
            with self.assertRaises(ValueError, msg=f"expected reject for {bad!r}"):
                _validate_ssh_dest(bad)
            with self.assertRaises(ValueError, msg=f"SshExecutor should reject {bad!r}"):
                SshExecutor(HostSpec(name=bad, local=False, ssh=bad))

        # Mock ssh that records argv and runs the remote command (`sh -s`) locally.
        argv_log = self.tmp / "ssh-argv.json"
        mock_ssh = self.tmp / "mock-ssh"
        mock_ssh.write_text(
            f"""#!{sys.executable}
import json, subprocess, sys
argv = sys.argv[1:]
with open({str(argv_log)!r}, "w", encoding="utf-8") as fh:
    json.dump(argv, fh)
sep = argv.index("--")
remote_cmd = argv[sep + 2:]
proc = subprocess.run(remote_cmd, stdin=sys.stdin.buffer)
sys.exit(proc.returncode)
""",
            encoding="utf-8",
        )
        mock_ssh.chmod(mock_ssh.stat().st_mode | stat.S_IXUSR)

        ssh_exec = SshExecutor(
            HostSpec("box-b", local=False, ssh="alice@box-b"), ssh_bin=str(mock_ssh)
        )
        tricky = "hello 'single' \"double\" $(echo pwn) `echo pwn` spaces"
        res = ssh_exec.run(["printf", "%s", tricky])
        self.assertTrue(res.ok, res.stderr_text)
        self.assertEqual(res.stdout_text, tricky)
        recorded = json.loads(argv_log.read_text(encoding="utf-8"))
        sep_idx = recorded.index("--")
        self.assertEqual(recorded[sep_idx + 1], "alice@box-b")
        self.assertEqual(recorded[sep_idx + 2 :], ["sh", "-s"])

        # Binary stdin payload (and empty stdin_bytes) over `sh -s` base64 heredoc wrapper.
        target_file = self.tmp / "dir with 'quotes' & $(x)" / "bin.dat"
        blob = b"\x00\x01hello\xff\xfe\nsecond line"
        ssh_exec.write_file(str(target_file), blob, mode=0o600)
        self.assertEqual(ssh_exec.read_file(str(target_file)), blob)
        empty_file = self.tmp / "dir with 'quotes' & $(x)" / "empty.dat"
        ssh_exec.write_file(str(empty_file), b"", mode=0o600)
        self.assertEqual(ssh_exec.read_file(str(empty_file)), b"")

    def test_remote_target_route_resolves_source_host_in_talk_and_cli(self) -> None:
        hosts = {
            "box-a": HostSpec("box-a", local=True),
            "box-b": HostSpec("box-b", local=False, ssh="user@box-b"),
        }
        captured_reqs: list[TeleportRequest] = []

        class CaptureEngine:
            def run(self, req: TeleportRequest, progress=None):
                captured_reqs.append(req)
                return TeleportResult(
                    ok=True,
                    source_host=req.source_host,
                    target_host=req.target_host,
                    source_session=req.session,
                    target_session=req.target_session or req.session,
                    warnings=["warn-1", "warn-2", "warn-3", "warn-4"],
                )

        # Talk mode: target.route="box-b" must make source_host="box-b", source_local=False,
        # so picker offers "box-a" (local) and NOT "box-b".
        hello = {
            "type": "hello",
            "protocol": "stdio-v1",
            "capabilities": ["client.pick", "client.notify"],
            "state_path": str(self.state_dir),
            "context": {
                "target": {"session_name": "demo", "route": "box-b", "host": "box-a"},
                "input": {},
            },
        }
        replies = [
            {"type": "reply", "id": 1, "result": {"status": "success", "value": {"kind": "pick", "id": "box-a"}}},
            {"type": "reply", "id": 2, "result": {"status": "success", "value": {"kind": "notified"}}},
            {"type": "reply", "id": 3, "result": {"status": "success", "value": {"kind": "notified"}}},
        ]
        stdin = io.StringIO("\n".join([json.dumps(hello), *(json.dumps(r) for r in replies)]) + "\n")
        stdout = io.StringIO()
        stderr = io.StringIO()
        rc = teleport_mod.run_talk(
            stdin=stdin,
            stdout=stdout,
            stderr=stderr,
            engine_factory=lambda _state: CaptureEngine(),
            discover_fn=lambda: ("box-a", hosts),
        )
        self.assertEqual(rc, 0, stderr.getvalue())
        self.assertEqual(len(captured_reqs), 1)
        self.assertEqual(captured_reqs[0].source_host, "box-b")
        self.assertFalse(captured_reqs[0].source_local)
        self.assertEqual(captured_reqs[0].target_host, "box-a")
        self.assertTrue(captured_reqs[0].target_local)

        frames = [json.loads(line) for line in stdout.getvalue().splitlines()]
        # Picker offered box-a (local), excluding box-b.
        self.assertEqual([i["id"] for i in frames[0]["effect"]["items"]], ["box-a"])
        # Exactly 2 notify frames (initial + final with inline warnings).
        notifies = [
            f["effect"] for f in frames if f.get("type") == "request" and f["effect"]["effect"] == "notify"
        ]
        self.assertEqual(len(notifies), 2)
        self.assertIn("Teleporting 'demo' -> box-a...", notifies[0]["message"])
        self.assertIn("warn-1", notifies[1]["message"])
        self.assertIn("warn-3", notifies[1]["message"])
        self.assertIn("+1 more", notifies[1]["message"])

        # CLI mode: target.route="box-b" also resolves source_host="box-b", source_local=False.
        captured_reqs.clear()
        cli_out = io.StringIO()
        cli_err = io.StringIO()
        cli_rc = teleport_mod.run_cli_action(
            env={
                "PHUX_ACTION_CONTEXT": json.dumps(
                    {
                        "target": {"session_name": "demo", "route": "box-b", "host": "box-a"},
                        "input": {"target_host": "box-a", "target_local": True},
                    }
                ),
                "PHUX_PLUGIN_STATE": str(self.state_dir),
            },
            stdout=cli_out,
            stderr=cli_err,
            engine_factory=lambda _state: CaptureEngine(),
            discover_fn=lambda: ("box-a", hosts),
        )
        self.assertEqual(cli_rc, 0, cli_err.getvalue())
        self.assertEqual(captured_reqs[0].source_host, "box-b")
        self.assertFalse(captured_reqs[0].source_local)

    def test_run_sh_socket_preservation_sentinel_and_user_fallback(self) -> None:
        probe = self.tmp / "probe-python"
        probe.write_text(
            f"""#!{sys.executable}
import json, os
print(json.dumps({{
    "PHUX_SOCKET": os.environ.get("PHUX_SOCKET"),
    "USER": os.environ.get("USER"),
    "XDG_RUNTIME_DIR": os.environ.get("XDG_RUNTIME_DIR"),
}}))
""",
            encoding="utf-8",
        )
        probe.chmod(probe.stat().st_mode | stat.S_IXUSR)

        base_env = {
            "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
            "HOME": str(self.tmp / "iso-home"),
            "PYTHON3": str(probe),
            "PHUX_BIN": str(self.fake_phux),
            "PHUX_PLUGIN_ROOT": str(PLUGIN_ROOT),
        }

        # 1. Custom PHUX_SOCKET is preserved; unset USER is populated via `id -un`.
        env1 = {**base_env, "PHUX_SOCKET": "/tmp/custom-user.sock"}
        p1 = subprocess.run(
            ["sh", str(SCRIPTS_DIR / "run.sh")],
            env=env1,
            capture_output=True,
            text=True,
            timeout=10,
            check=True,
        )
        d1 = json.loads(p1.stdout)
        self.assertEqual(d1["PHUX_SOCKET"], "/tmp/custom-user.sock")
        self.assertTrue(bool(d1["USER"]))

        # 2. Action sentinel /dev/null/phux-action.sock is unset.
        env2 = {**base_env, "PHUX_SOCKET": "/dev/null/phux-action.sock"}
        p2 = subprocess.run(
            ["sh", str(SCRIPTS_DIR / "run.sh")],
            env=env2,
            capture_output=True,
            text=True,
            timeout=10,
            check=True,
        )
        d2 = json.loads(p2.stdout)
        self.assertIsNone(d2["PHUX_SOCKET"])

        # 3. TELEPORT_PHUX_SOCKET takes highest precedence.
        env3 = {
            **base_env,
            "PHUX_SOCKET": "/tmp/custom-user.sock",
            "TELEPORT_PHUX_SOCKET": "/tmp/override.sock",
        }
        p3 = subprocess.run(
            ["sh", str(SCRIPTS_DIR / "run.sh")],
            env=env3,
            capture_output=True,
            text=True,
            timeout=10,
            check=True,
        )
        d3 = json.loads(p3.stdout)
        self.assertEqual(d3["PHUX_SOCKET"], "/tmp/override.sock")


if __name__ == "__main__":
    unittest.main()
