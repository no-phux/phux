# phux Teleport (`com.phux.teleport`)

Teleport a phux session — its tabs, panes, working directories, git state, and resumable coding-agent conversations — from one phux host to another over batch-mode SSH.

## Requirements

- **Passwordless / batch-mode SSH** between the local machine and any remote host (`ssh -o BatchMode=yes`). Remote commands are piped to `sh -s` over stdin so remote login shells (`bash`, `zsh`, `fish`, `csh`, `dash`) work without quoting issues.
- `phux` installed on both source and target hosts (standard user/Homebrew/Cargo/OpenCode bin directories are added to remote `PATH`).

## What Teleports

- **Session layout**: tabs, panes (reconstructed as vertical splits per tab), working directories, and custom non-default pane titles (`phux new`, `phux spawn`, `phux rename --`; default/empty `"shell"` titles are left unfrozen).
- **Git repositories**:
  - Matches existing checkouts on the target host by normalized `origin` URL (so `git@github.com:org/repo.git` matches `https://github.com/org/repo`) and saved path mappings in `$PHUX_PLUGIN_STATE/path-map.json` (or `$XDG_STATE_HOME/phux/plugins/com.phux.teleport/path-map.json`).
  - Searches only explicit workspace roots (`TELEPORT_DIR`, `TELEPORT_WORKSPACE_ROOT`, and `~/workspace`, `~/code`, `~/projects`, `~/src`, `~/dev`, `~/repos`), skipping `.teleport-worktrees`, `.git`, `node_modules`, `target`, `.cache`, `.local`, and `.venv` — never blindly walking all of `$HOME`.
  - Transfers unpushed commits via a `0700`-scoped `git bundle`, staged/unstaged changes (including binary diffs) via `git diff --no-ext-diff --no-textconv --src-prefix=a/ --dst-prefix=b/ HEAD --binary`, and untracked non-ignored files via a traversal-checked tar stream.
  - **Never clobbers target checkouts or local files**: checks `git status --porcelain --untracked-files=all` plus conflicts with untracked/`--include`d files (such as an existing `.env`). If the target repo is dirty, on a different branch, diverged, or already contains conflicting files, Teleport preserves it and creates a sibling worktree under `<parent>/.teleport-worktrees/<repo>-<branch>-<sha>`.
  - Clones fresh repos into your target workspace root when no matching checkout exists.
- **Coding-agent conversations**:
  - **OpenCode**: `opencode session export` -> `opencode session import --directory <mapped_cwd>` -> `opencode --session <id>` (if the session already exists on target, Teleport keeps the existing target session and warns).
  - **Claude Code**: copies `~/.claude/projects/<encoded-cwd>/<id>.jsonl` with `cwd` rewritten on strict LF boundaries -> `claude --resume <id>`.
  - **Codex**: copies `~/.codex/sessions/<rel_path>` with `payload.cwd` rewritten on strict LF boundaries -> `codex resume <id>`.
  - **Non-clobber transcript default**: on the same host at the same path, Teleport keeps the transcript in place. If a differing transcript already exists at the destination path, Teleport preserves the destination copy and emits a warning; pass `--replace` to back it up to `<dest>.teleport-bak-<timestamp>` before overwriting.
- **Plain shells**: optionally captures the last 200 lines of scrollback (`phux snapshot`), saves it under `$XDG_STATE_HOME/phux/teleport-scrollback/` (default `~/.local/state/phux/teleport-scrollback/`), and prints it before starting your shell.

## What Stays Behind & Safety Guards

- **Live non-shell processes** (e.g. `vim`, `htop`, dev servers) cannot be migrated live; Teleport starts a fresh shell in the mapped directory and emits a warning.
- **Non-terminal, detached, or hidden blocks** are skipped and reported in warnings.
- **Gitignored files** (e.g. `.env`, `.dev.vars`, build caches) are skipped by default; notable env files are reported in warnings. Pass `--include` or set `TELEPORT_INCLUDE` to opt specific globs in.
- **Source session (`--move` safety)**: Teleport copies/parks the source session by default so a network drop never loses work. With `--move` (or `"move": true`), Teleport kills the source session by key (`phux kill --yes -- ^<session_key>`) only when the transfer was complete (no skipped blocks, adapter failures, non-shell fallbacks, or git sync errors) and a final re-check confirms no agent pane started working — otherwise the source session is preserved with a warning unless `--force` is set.
- **Atomic `--replace`**: when `--replace` targets an existing session name, Teleport creates the replacement under a temporary session name first, and only kills the old session and renames the replacement after all panes are created; on failure, the partial temp session is cleaned up and the existing target session stays intact.
- **Busy agent guard**: if any agent pane reports `state == "working"`, Teleport refuses unless `--force` (or `"force": true`) is set.

## Usage

### Desktop Drag-and-Drop (`session-drop`)

Drag a session onto another computer in the phux sidebar. The client invokes the `drop` action (`stdio-v1`) with `source_session`, `source_host`, `source_local`, `target_host`, and `target_local`, emitting an initial status notification and a final summary notification (with inline warnings if any).

### Command Palette

Run **Teleport session to another host** from the command palette. When invoked on a remote session, Teleport honors `target.route` to identify the remote source host. When no target host is prefilled, Teleport lists registered hosts (`phux host ls --json`) via `client.pick`, then teleports the session.

### Legacy Action (`cli`)

```sh
PHUX_ACTION_CONTEXT='{"target":{"session_name":"work"},"input":{"target_host":"macbook","move":false}}' \
  sh scripts/run.sh cli
```

### Direct CLI

```sh
# Copy session "work" from local host to "macbook"
sh scripts/run.sh --session work --to macbook

# Preview without mutating target
sh scripts/run.sh --session work --to macbook --dry-run --json

# Move session, include .env files, and override busy-agent guard
sh scripts/run.sh --session work --from gcp-dev --to macbook --move --force --include .env,.dev.vars
```

## Environment Variables

| Variable | Purpose |
| --- | --- |
| `TELEPORT_WORKSPACE_ROOT` | Preferred workspace root on the target host for finding/cloning repos (default search order: `~/workspace`, `~/code`, `~/projects`, `~/src`, `~/dev`, `~/repos`). |
| `TELEPORT_DIR` | Explicit target workspace directory override (takes precedence over `TELEPORT_WORKSPACE_ROOT`). |
| `TELEPORT_INCLUDE` | Comma-separated gitignored file globs to copy (e.g. `.env,.env.local,.dev.vars`). |
| `TELEPORT_PHUX_SOCKET` | Explicit `PHUX_SOCKET` override (highest precedence). Otherwise `scripts/run.sh` preserves a user-set `PHUX_SOCKET` and only unsets the desktop action sentinel `/dev/null/phux-action.sock`. |
| `XDG_STATE_HOME` | Base state directory for saved shell scrollback (`$XDG_STATE_HOME/phux/teleport-scrollback/`) and default path-map storage (`$XDG_STATE_HOME/phux/plugins/com.phux.teleport/`). |

## Adding a New Agent Adapter

Subclass `AgentAdapter` in `scripts/adapters.py` and implement:

1. `matches(self, pane: PaneInfo) -> bool`
2. `capture(self, pane, src_exec, staging_dir, *, include_scrollback=True) -> AgentBundle`
3. `restore(self, bundle, mapped_cwd, dst_exec, *, session_name="session", pane_index=0, same_host=False, replace=False) -> RestoreResult`

Register it with `AdapterRegistry.register(MyAdapter())` (inserted automatically before the `ShellAdapter` fallback).
