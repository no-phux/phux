---
group: automate
order: 6.1
nav: Workspace results
---

# Workspace results

Read `--json` output from commands that arrange panes, open projects and
worktrees, record sessions and set up themes and skills.

See the [CLI reference](./reference/cli.md) for arguments and
[CLI results](./cli-results.md) for sessions, panes and runs.
Read [errors on stderr](./scripting.md#json-output-and-errors) separately.

## Resources and layout

The remaining tables omit `schema_version` where present. A command report
contains `command`, `ok` and `lines[]`. Keep enrollment, pairing, ticket
and grant results out of logs.

| Command | Fields |
| --- | --- |
| `share`, `workload` | Parent option inherited by the selected subcommand. Both parents require a subcommand. |
| `snapshot` | Pane v3: `pane`, `cols`, `rows`, `cursor`, `lines`, `scrollback`; optional `title`, `cells`, `soft_wrap`, `truncated`, `truncated_reason`, `rendered`, `rendered_error`. Rendered view v1: `cols`, `rows`, `cursor`, dense `cells[]`. See [snapshot JSON](./scripting.md#snapshot-json) for resource variants. |
| `watch` | One [watch event](./resource-kinds.md#watch-events) per line. |
| `whoami` | Server record: `principal`, `credential_id`, `auth_route`, `peer_uid`, `serving_user`, `host`, `server_version`, `ssh_client`, `peer_pane`; `pane`, `pane_problem`, `pane_doubt`. |
| `cp` | `src`, `dst_host`, `dst_path`, `bytes`, `sha256`. |
| `notify`, `seen` | Respectively `terminal` and `note`; `terminals`. |
| `open-url`, `pane link`, `reopen` | Respectively `url`, `opened`; `id`, `link`; `terminal_id` (string). |
| `tag add`, `tag rm`, `tag ls` | `action`, `terminals[]` (`terminal`, `tags`). |
| `insert-pane`, `swap-pane` | `operation`, `session_id`. Insert adds `target_terminal_id`, `new_terminal_id`, `direction`, `ratio`. Swap adds `first_terminal_id`, `second_terminal_id`. Beside each `…terminal_id`, here and in the next two rows, `…at` is the target for it: `@N`, or `HOST/@N` on another computer, where the number is of that computer. |
| `slot add`, `slot out`, `slot next`, `slot prev` | `operation`, `session_id`, `terminal_id`. Add includes `slot_terminal_id`. Out includes `direction`, `ratio`. |
| `mv` | Pane placement: `operation`, `session_id`, `source_terminal_id`, `target_terminal_id`, `direction`, `ratio`; cross-session adds `source_session_id`, `cross_session`. Session destination uses the organization receipt below. |
| `rm`, `lock`, `unlock`, `relaunch` | Organization commit: `verb`, `target` (`HOST/@N` on another computer), `key`, `revision`, `terminal_id`. Raw relaunch may instead report `verb`, `operation`, `admission`, `execution`. |
| `restore` | `restored[]`. Dry run (`dry_run: true`): `key`, `action`. Applied: `key`, `result`, plus `terminal_id` on relaunch or `code`, `message`, `review` on refusal. |
| [`archive import`](./compatibility.md#session-archive-json) | `--plan --json` wraps lines. Otherwise, with or without `--json`: v2 `restored[]`, `skipped_existing[]`, optional `warnings[]` (`session`, `message`), `failed[]` (`name`, `reason`, exit 1). |
| `organize` | `operation`, `dry_run`, `creates[]` (`session`, `repository`), `moves[]` (a tab: `blocks`, `from`, `to`, and how many `belong` there), `renames[]` (`from`, `to`), `stays[]` (`blocks`, `session`, `why`), `failures[]`. Undo: `operation`, `undone`, `failures[]`. Exit 1 when something failed. |

## Projects and repositories

| Command | Fields |
| --- | --- |
| `project init`, `project trust`, `project untrust` | Command report. |
| `project list`, `project status` | `projects[]` (`name`, `path`, `root`, `recipe`, `session`, `open`). Status: `path`, `recipe`, `present`, `explicit`, `trusted`, `sha256` (null if absent). |
| `project open` | `project`, `path`, `session`, `created`, `terminal_id` (null in a session that was emptied). |
| `project link`, `project unlink` | `session`, `session_id` and nullable `project`. |
| `worktree list`, `worktree new`, `worktree open`, `worktree remove` | `path`, `session`, nullable `branch`. `worktrees[]` adds `detached`, `current`, nullable `head`, `bound` (null offline). New/open add numeric `terminal_id`; remove adds `killed_session`, `left_running[]`, `removed: true`. |
| `git status`, `git branches`, `git diff`, `git log`, `git show`, `git pr` | `terminal_id` and `answer`. See [Git results](./mcp-tools.md#git-results) for every `kind` and nested field. A `refused` answer goes to stdout with exit 1. |

## Recordings and setup

| Command | Fields |
| --- | --- |
| `rec`, `rec mark`, `play` | Record: `path`, `format`, `bytes`, `duration_ms`, `frames`, `cols`, `rows`, `truncated`. Mark: `label`, `recordings`. Play: `terminal_id`, `path`, `cols`, `rows`, `events`, `speed`, `idle_limit`, `duration_ms`, `passes`. |
| `theme list`, `theme show`, `theme install` | List: `active`, `file`, `themes`. Show: `theme` (`name`, `path`, `source`, `mode`, `colors`, `ansi16`, `contrast`). `source` is `installed`, `plugin` or `built_in`; a built-in theme has no `dir` and no `path` (null). Install: `installed` and `mode` for one entry; `installed[]` for a collection. |
| `theme set`, `theme remove`, `omarchy setup`, `omarchy remove` | Command report. |
| `omarchy status` | `checks` maps check names to booleans. |
| `terminfo status`, `terminfo setup`, `terminfo host` | Status: `term`, `configured`, `reason`, `entry`. Setup: `entry`, `ssh_guard`, `term`. Host: `host`, `installed`. |
| `skill setup`, `skill status`, `skill remove` | `schema: "phux.skill-setup/v1"`, `action`, `dry_run`, `scope`, `agents[]` (`agent`, `detected`, `skill`, `hook`). |
| `migrate` | `sources`, `agent`, `config_path`, `theme`, `launched`, `prompt_bytes`, `prefix`, `mode`. Print mode may include `prompt`. |
