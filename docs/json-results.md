---
group: automate
order: 5
nav: JSON results
---

# JSON results

Read JSON from agents, shares and configuration.

For sessions, panes, durable terminals, diagnostics and hosts, see
[CLI results](./cli-results.md).

Keep stdout and stderr separate. Check the [error format](./scripting.md#json-output-and-errors)
and these exceptions before decoding stdout:

- `phux share create --json` currently prints a TOML configuration
  snippet on success, including the share name and directory.
- When `phux agent wait --json` times out (124), stdout reports
  `satisfied: false` and `edge: null`; stderr reports `timed_out`.
- When some sessions fail, `phux archive import --json` still prints
  its summary on stdout and exits 1. `failed[]` names each session and
  its reason; stderr repeats them one per line. See
  [CLI results](./cli-results.md).
- `phux share changes --json NAME` returns an unversioned object on
  stdout. For `op: "changes"`, pass `cursor` to `--after` even if
  `changes[]` is empty. For `op: "cursor_expired"` (exit 1), list the
  share again and resume from `oldest`. For `op: "error"` (exit 1),
  read the top-level `code` and optional `detail`, `current_rev` and
  `current_sha`.

`service install`, `config init`, `theme set` and `project trust` print one
success document:

```json
{"schema_version":1,"command":"config init","ok":true,"lines":["wrote /home/me/.config/phux/config.toml"]}
```

`lines` is for people; branch on the exit status.

A mutation failure may carry `error.recovery`:

```json
{"operation_id":"12345678123456781234567812345678","scope":{"kind":"organization_authority"},"effect_certainty":"unknown","next_action":"reconcile"}
```

- `effect_certainty` is `not_applied`, `applied`, or `unknown`. It describes
  effects, not task success: delivered input may not have been read.
- `next_action` is `retry_same_operation`, `retry_new_operation`, or
  `reconcile`. **Never resend input whose delivery is unknown**; read the
  pane first.
- `scope.kind` (`work_store`, `organization_authority`,
  `input_server_incarnation`, `mcp_adapter`) says which domain the ID
  belongs to; equal IDs in different scopes are unrelated. An omitted
  `scope.id` is unknown, not inferable.

Do not parse identities out of messages. Mail has its own
[recovery rules](./agents.md#mail-and-path-claims).

## Agent and mail results

These v1 results include `schema_version`. `?` marks nullable fields.
For input receipts, save `operation_id` first. A state change alone cannot prove delivery.

| Command with `--json` | Fields to read |
| --- | --- |
| [agent list](./reference/cli.md#phux-agent-list), live `show`, live `explain` | `agents[]` even for a single target. Reports include `terminal`, `session`, `window`, `agent` (`id`, `label`, `kind`), `state`, `confidence`, `attention`, `title`, `cwd`, `sources`, `explanation`, `agent_session`, `address` and `address_refusal`. |
| `agent explain --file` | Offline `capture` metadata and `explain` evidence. |
| `agent set`, `agent clear` | `action`, `terminal`, `record` (null on clear). |
| `agent fork` | `terminal_id`, `parent`, `placement`, `integration`, `plugin`, `argv`. |
| `agent session open` | `resource`, `parent`, `provider`, `native_id?`. |
| `agent session close` | `resource`, `closed: true`. No session: `no_agent_session`, exit 2. |
| `agent report-state`, `agent install-claude`, `agent uninstall-claude` | `command`, `ok`, `lines[]`. |
| `agent native-command` | `agent_session_id`, `activation`, `result` (`operation_id`, `disposition`, nullable `detail`). |
| `agent emit` | `resource`, `type`, `seq?`, `ts_ms?` (Unix ms). |
| `notify` | `terminal`, `note`. |
| `notify-mode`, `seen` | `terminals[]`; `notify-mode` also returns `mode`. |
| `agent log` without `--follow` | `resource`, `records[]`; `parent?`, `provider?`, `native_id?`. |
| [agent start](./reference/cli.md#phux-agent-start) | `terminal`, `name`, `kind`, `integration`, `started`, `ready`, `readiness?`. `--no-wait` sets `readiness?` to null and omits `state` and `shell_check`. |
| [agent wait](./reference/cli.md#phux-agent-wait) | `satisfied`, `terminal?`, `baseline?`, `state?`, `edge?` (`from`, `to`, `via`), `agent?`, `observations`, `detection?`. |
| [agent prompt](./reference/cli.md#phux-agent-prompt) | `terminal`, `delivery`, `operation_id`, `agent`, `pre_submit_state`, `submit_ms`, `attempts`, `transition_observed`, `matched_by?`, `edge?`, `waited_ms?`, `degraded_to_polling`, `staleness_bound_ms: null`. |
| [agent send-keys](./reference/cli.md#phux-agent-send-keys) | `terminal`, `agent`, `keys`, `verified`, `delivery`, `operation_id`, `attempts`. |
| [agent answer](./reference/cli.md#phux-agent-answer) | `terminal`, `ask` (`id`, `question`, `suggestions`), `answer`, `source`, `operation_id` (UUID), `delivered: true`. |
| [mail send](./reference/cli.md#phux-mail-send) | `mail` object, `operation_id`, `scope`, `replayed`. |
| `mail read`, `mail wait` | `reader`, `mail[]`. Wait adds `text` and, for a nonempty leased batch, `receipt`. |
| `mail ack` | One `mail` object. |
| `mail release`, `mail settle` | `reader` and respectively `released` or `settled`. |

For `agent native-command`, read the receipt even on exit 2. `queued`,
`admitted` and `completed` exit 0; only `completed` confirms completion.
`refused` and `unknown` exit 2. Never automatically resend an `unknown`
operation. Without `--json`, stdout carries the receipt itself.

Mail above also carries `schema: "phux.coord/v1"`. Messages contain
`id`, `thread`, `from`, `to` (array), `body`, `created_at`, and read and
acknowledgement timestamps (`read_at`, `acked_at`). `mail hook-context`
instead writes a hook reply. For matching tool inputs and outputs, see
[MCP](./agents.md#mcp).

## Structured questions

These commands print JSON without a `--json` flag. `phux agent questions`
returns `schema_version`, `authority`, `resource`, `context` and
`questions[]`. Check `context.type` before interpreting an empty list:
`provider` includes `connected`; `pty` supplies advisory evidence;
`none` has no question owner.

| `questions[].type` | Fields |
| --- | --- |
| `provider` | `reference`, `question`, `response_supported`, `response_reserved`. Preserve the entire `reference` for the [human response](./acp.md#answering-a-permission-question). |
| `pty_evidence` | `source`, `id`, `question`, `suggestions[]`. Suggestions are display text. |

`agent respond-question` and `agent question-receipt` return
`schema_version`, `operation_id` (a nonzero unsigned 64-bit decimal
string without leading zeros), `disposition`, nullable `awaiting_dispatch`
and nullable `detail`. A `queued`, `admitted` or `completed` receipt exits
0, `refused` exits 1 and `unknown` exits 3. For an uncertain response,
look up the original reference and ID with `question-receipt`.

## Agent setup and usage

These `--json` reports identify their format by `schema`:

- `agent install-shim` and `agent uninstall-shim`: `phux.agent-shims/v1`,
  `action` (`install` or `uninstall`) and `agents[]`. Each row has `agent`,
  `state` and optional `path`, `rc`, `reason`. Any `failed` row exits 1
  with the report on stdout.
- `agent usage`: `phux.usage/v1`, `host`, `observed_at_ms` and `plans[]`.
  Each plan has `provider`, `harness`, `plan`, `label`, `account`, `source`,
  `status`, `error`, `fetched_at_ms` and `windows[]` (`id`, `label`,
  `minutes`, `used_percent`, `resets_at_ms`). Usage can exceed 100%.

## Document and page results

These `phux agent` commands return `schema_version: 1` with `--json`.

| Command | Additional fields |
| --- | --- |
| `tree open`, `surface open` | `resource`, `parent`, `app` (the value of `--app` or `--window`), nullable `control`. |
| `doc open` | `resource`, `parent`, `content_type`, nullable `name`. |
| `tree publish`, `surface publish`, `doc publish` | `seq`, `ts_ms`. |
| `tree snapshot`, `tree follow` | `seq`, `document` (null before the first publication). |
| `doc snapshot`, `doc follow`, `surface snapshot`, `surface follow` with `--out FILE` | `seq`, `bytes`, `format`, `width`, `height`, `content_type`, `out`. |
| `tree click` | `node`, `role`, `name`, `path`. For `semantic`, `surface` and `pixel` are null. For `pixel`, they identify the surface and `[x, y]`. |
| `surface targets` | `targets[]` (`kind`, `target`, `label`). |
| `page navigate`, `click`, `drag`, `key`, `paste`, `scroll`, `type` | `sent` (resource selector). |
| `page copy` | `text`. |

`follow` prints one record per delivered update. For a surface or typed
document, use `--out FILE` to keep raw bytes off stdout. A zero-byte
update leaves the file untouched. Check stderr for write failures:
`follow` can continue after a failed write.

## Configuration inputs and provenance

See [types and enums](./spec/config.schema.json) and [annotated defaults](./reference/config.md).
Validate before reloading:

```sh
phux config check candidate.toml
phux config show --layers --json | jq '.keys[] | select(.key == "sidebar.width")'
```

The second command inspects the active files. Its `config_path` names the
config, `layers[]` contains `index`, `kind` and `path`, and `keys[]` maps
each `key` to its one-based `layer` and optional `element_layers` for arrays.

`phux config check --json` has three outcomes:

| Exit | Result |
|---|---|
| 0 | Report on stdout, `ok: true`. A missing default file uses shipped defaults and sets `exists: false`. |
| 1 | Report on stdout, `ok: false`. Inspect `findings[]` for errors. |
| 2 | `invalid_config` error on stderr for malformed TOML, an unreadable file or a missing explicit path. |

The report includes `schema_version: 1`, `config`, `exists`, `ok`,
`truncated` and `findings[]` (`path`, `fault`, `severity`, `message`,
`origin`). If `truncated` is true, fix the listed problems and run it again.

These integer bounds are inclusive. `config check` checks them even when
the JSON schema only specifies an unsigned type.

| TOML key | Default | Accepted range |
|---|---:|---:|
| `defaults.history-bytes` | 10485760 | 0–67108864 |
| `defaults.agent-log-bytes` | 4194304 | 0–67108864 |
| `defaults.event-journal-bytes` | 1048576 | 0–67108864 |
| `defaults.event-journal-entries` | 4096 | 0–1048576 |
| `defaults.approval-max-pending` | 64 | 0–1024 |
| `defaults.approval-max-pending-total` | 1024 | 0–65536 |
| `defaults.approval-ttl-secs` | 120 | 1–86400 |
| `defaults.retain-on-exit-max` | 256 | 0–4096 |
| `limits.metadata-value-bytes` | 262144 | 4096–4294967295 |
| `restore.scrollback` | 0 | 0–10000 |

See also [bindings](./reference/keys.md), [desktop shortcuts](./reference/app-keys.md)
and [environment variables](./reference/environment.md).

### Effective limits

The values below can parse successfully and still change at runtime.
`defaults.retain-on-exit-max-secs` (86400) caps both the default
`retain-on-exit-secs` (600) and explicit retention requests.
`sidebar.hosts-refresh-secs` defaults to 10 and has a floor of 2.
`sidebar.agents-share` (50) accepts 0–255. Zero hides the panel.
When the sidebar has content and at least two rows left after plugins
and the footer, a positive percentage gives each panel at least one row.

The desktop app clamps these `[rune]` values on load.
Defaults assume no saved preference. A file value wins at startup.

| Key | Default | Effective range |
| --- | --- | --- |
| `font-size` | 13 | 8–32 points |
| `interface-size` | 100 | 80–200% |
| `glass` | 0 | 0–100% |
| `sidebar-width` | Auto (208–264) | 160–480 points when set |
| `quick-terminal-size` | 0.4 | 0.2–0.9 of display height |
| `line-height` | 1.3 | 1–2 times text size |
| `cell-width` | 0 | −0.2–0.5 times text size added per cell |
| `font-weight` | 400 | 100–900 |
| `minimum-contrast` | 1 (off) | 1–21 |
| `cursor-thickness` | 2 pixels | 0.5–4 points when set |
| `cursor-blink` | `"program"` | 100–2000 ms per phase for integers |

Blink speeds: `"fast"` 350 ms, `"normal"` and `"program"` 600 ms,
`"slow"` 900 ms, `"off"` disables blinking.

### Configuration reports

These reports use `schema_version: 1` except `config agents`, which uses 2.

| Command with `--json` | Fields |
| --- | --- |
| `config path` | `path`, `exists`. |
| `config show` | Requires `--layers`. See [configuration inputs and provenance](#configuration-inputs-and-provenance) for `config_path`, `layers[]` and `keys[]`. |
| `config init` | `command`, `ok`, `lines[]`. |
| `config reload` | `command`, `ok`, `lines[]`, `applied` (`true` on confirmation, `null` for older servers). Server refusal keeps the running config and returns an error document (exit 1). |
| `config keys` | `prefix` (`keys`, `source`), `bindings[]` (`table`, `keys`, `action`, `args`, `source`), `skipped[]` (`binding`, `error`). |
| `config agents` | `live`, `agents[]` (see below). |
| `config plugins` | `plugins[]` with `id`, `name`, `version`, `min_phux_version`, `description`, `manifest_path`, `plugin_root`, `enabled`, `platforms`, `build`, `agents`, `actions`, `events`, `panes`, `links`, `profiles`. |
| `config distro list` | `distros[]`, `search_dirs[]`. |
| `config distro current`, `config distro use`, `config distro off` | `config`, `distro`, `reload_required`, `message`. |
| `config labs list` | `config`, `developer_mode`, `labs[]` (`id`, `title`, `detail`, `scope`, `value`, `default`, `state`), `unknown`. |
| `config labs developer`, `config labs set` | `key`, `value`, `message`. |
| `config import-tmux` | `toml`, `entries`, `notes`, `saved`, `applied`. |
| `config run` | `plugin_id`, `action_id`, `command` (argument array), `cwd`, `outcome`, nullable `exit_code`, `stdout`, `stderr`, `duration_ms`. |

`live: false` means no live feed was available, including when the server
could not be reached. Each `config agents` row has `plugin_id`, `plugin_enabled`, `id`, `label`,
`description`, `contexts`, `state`, `attention`, `source`, `declared` and
`runtime`. `declared` preserves the manifest's `state` and `attention`.
When `source` is `runtime`, the live values take precedence. The matching
record includes `terminal`, `name`, `state`, `attention`, `asked` and
optional `kind` and `session`. Otherwise `source` is `manifest` and
`runtime` is null.

For `config run`, check `outcome` even on exit 125. `timed_out` exits 125;
`completed` returns the action's exit code if it fits in 0–255, otherwise 1.

## Plugin and Lua results

Plugin reports use `schema_version: 1`. A registry entry includes the
manifest fields plus `manifest`, `manifest_path` and `enabled`.

| Command with `--json` | Fields |
| --- | --- |
| `plugin list`, `plugin inspect` | `plugins[]`, `health`, `package_observer` (`available`, `source`, `reason`, `diagnostics`). |
| `plugin validate` | Success: `valid: true`, `plugins[]`. Invalid explicit manifest: exit 1, `error.code: "registry"` on stderr. |
| `plugin link`, `plugin unlink` | Registry entry under `plugin` for link or `removed` for unlink. |
| `plugin enable`, `plugin disable` | `plugin` for a registry entry or `builtin` (`name`, `enabled`) for a built-in. |
| `plugin new` | `created` (`id`, `name`, `version`, `min_phux_version`, `dir`). |
| `plugin state-path` | `id`, `state_path`. |
| `plugin log` | `path`, `runs[]`. With `--startup`, only `logs[]` (`plugin_id`, `startup_id`, `path`, `tail`) alongside the version. |
| `plugin install` | `installed` (`id`, `version`, `dir`, `source`, `ref`, `branch`, `subdir`, `rev`, `note`, `enabled`). |
| `plugin update`, `plugin restore` | `updated[]` or `restored[]` respectively, each row with `id`, `version`, `rev`, `dir`. |
| `plugin remove` | `removed` (`id`, `unlinked`, `uninstalled`, `directory`). |

[Lua](./lua.md) commands have no common envelope:

| Command with `--json` | Result |
| --- | --- |
| `lua check` | Object with `file`, `rex_api`, counts for `actions`, `bindings`, `removals` and `modes`, `settings`, `error`, `diagnostics[]` (`level`, `source`, `message`) and `ok`. |
| `lua actions` | Array of `name`, `title`, `description`, `category`, `args`, `source` records. |
| `lua keymap` | Array in lookup order, each entry with `key`, `phux`, `action`, `args`, `source`. |
| `lua do` | The result value itself. A null result leaves stdout empty. |

## Claims, chat and missions

These `--json` documents carry `schema_version: 1` and a `schema` string.

### Claims (`phux.coord/v1`)

| Command | Fields |
| --- | --- |
| `claim take` | `holder`, `claim` (`outcome`, `claims[]`). `granted` covers every requested path. `conflict` exits 1 with the blocking claims and acquires nothing. |
| `claim list` | `claims[]`. |
| `claim renew` | `holder`, `claims[]`. |
| `claim release` | `holder`, `released`. |

Each claim has `path`, `holder`, `exclusive`, `fence`, `note`, `expires_at`
(Unix seconds). Keep the original `fence` for renewal.

### Chat (`phux.chat/v1`)

| Command | Fields |
| --- | --- |
| `chat send` | `state: "stored_on_hub"`, `mail`, `operation_id`, `replayed`. |
| `chat read` | `mail[]`, `consumes_delivery: false`. |
| `chat ack` | `mail`. |
| `chat status` | `record`, `conversation_id`, `mailbox_reachable`, `local_address`, `peer_address`, `peer_confirmed_welcome`, `agent_delivery`, `authority`. |
| `chat invite`, `chat join` | Both include `state`, `conversation`, `record`, `local_address`, `peer_address`. See below for the remaining fields. |

`welcome_stored` (invite) adds `invite`, `expires_at`, `ticket_id`,
`welcome_id`, `invite_ms`, `authority` and `peer_joined`. Keep the invite
private. `welcome_received` (join) adds `welcome`, `join_ms`, `confirmation`
and `agent_delivery`. Hub storage alone cannot confirm agent delivery.

### Missions (`phux.mission/v1`)

All replies include `verb`. `mission list` returns `tasks[]`; `mission show`
returns `task`. Each task contains `id`, `alias`, `repo`, `title`,
`description`, `state`, `revision`, `archived`, `created_at`, `updated_at`.

`mission add`, `mission edit`, `mission archive`, `mission restore` and
`mission start` return `task`, `operation_id` and `idempotent_replay`.
`mission start` also returns:

- `disposition` (`started` or `queued`) and nullable `queue_position`.
- `run` (`id`, `ordinal`, `agent_kind`, `model`, `state`).
- Nullable `binding` (`session`, `session_key`, nullable `terminal_id`,
  optional `execution`, `worktree_path`, `branch`, `tab_title`).

## Shares

Local store answers have an `op` field and no version envelope. On exit 1,
check stdout for `error` or `cursor_expired` as described above.

| Command with `--json` | `op` | Fields |
| --- | --- | --- |
| `share ls` | `ls` | `prefix`, `entries[]` (`name`, `directory`, `size`, `rev`), `baselined`. |
| `share grep` | `grep` | `matches[]` (`path`, `line`, `text`), `truncated`. |
| `share read` | `read` | `rev`, `sha256`, `size`, `offset: 0`, `data` (byte array). |
| `share write` | `write` | `rev`, `sha256`, `size`, `seq`, `staged`. |
| `share edit` | `edited` | `path`, `rev`, `sha256`, `size`, `seq`. |
| `share mv` | `moved` | `from`, `to`, `rev`, `sha256`, `seq`. |
| `share rm` | `removed` | `path`, `seq`. |
| `share restore` | `restored` | `path`, `seq`, `rev`. |
| `share changes` | `changes` | `cursor`, `changes[]` (`seq`, `path`, `op`, `rev`, `sha256`, `size`, `actor_credential`, `ts` in Unix milliseconds). |

`share pull` and `share push` have no successful copy receipt in this
build. The client refuses a success reply without a file body.

`share confirm` returns `schema_version: 1`, `approval` and `decision`.
Grant management uses the same version and identifies the result by
`operation`. Keep grant and ticket output out of logs.

| Command | `operation` | Fields |
| --- | --- | --- |
| `share grant` | `share-grant` | `credential_id`, `share`, `expires_at`, `registry_generation`, `certificate_written`, optional `certificate_chain`. |
| `share grant` | `share-ticket` | `ticket_id`, `secret`, `share`, `credential_seconds`, `ticket_expires_at`. |
| `share grants` | `share-grants` | `registry_generation`, `grants[]` (`credential_id`, `status`, `share`, `expires_at`, `revoked_at`). |
| `share revoke` | `share-revoke` | `credential_id`, `revoked_at`, `newly_revoked`, `registry_generation`. |
| `share revoke` | `share-revoke-ticket` | `ticket_id`, `revoked`. |
