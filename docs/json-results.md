---
group: automate
order: 5
nav: JSON results
---

# JSON results

Read JSON from agents, mail, shares, plugins, Lua, claims, chat and missions.

For sessions, panes and durable terminals, see [CLI results](./cli-results.md).
For layout, projects, recordings and setup, see [Workspace results](./workspace-results.md).
For diagnostics, services, hosts and access, see [Host results](./host-results.md).

Keep stdout and stderr separate. Check the [error format](./scripting.md#json-output-and-errors)
and these exceptions before decoding stdout:

- `phux share create --json` currently prints a TOML configuration
  snippet on success, including the share name and directory.
- When `phux agent wait --json` times out (124), stdout reports
  `satisfied: false` and `edge: null`; stderr reports `timed_out`.
- When some sessions fail, `phux archive import --json` still prints
  its summary on stdout and exits 1. `failed[]` names each session and
  its reason; stderr repeats them one per line. See
  [Workspace results](./workspace-results.md#resources-and-layout).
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
[recovery rules](./agent-reference.md#mail-and-path-claims).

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
document, `--out FILE` keeps raw bytes off stdout; a zero-byte update leaves
the file untouched. Check stderr for write failures: `follow` continues
after a failed write.

## Configuration inputs and provenance

Moved to [Configuration results](./config-results.md): inputs and provenance,
[effective limits](./config-results.md#effective-limits) and
[configuration reports](./config-results.md#configuration-reports).

## Plugin and Lua results

Plugin reports use `schema_version: 1`. A registry entry includes the
manifest fields plus `manifest`, `manifest_path` and `enabled`.

| Command with `--json` | Fields |
| --- | --- |
| `plugin list`, `plugin inspect` | `plugins[]`, `health`, `package_observer` (`available`, `source`, `reason`, `diagnostics`). |
| `plugin validate` | Success: `valid: true`, `plugins[]` (each with `skipped[]`, parts for a newer phux). Invalid explicit manifest: exit 1, `error.code: "registry"` on stderr. |
| `plugin link`, `plugin unlink` | Registry entry under `plugin` for link or `removed` for unlink. |
| `plugin enable`, `plugin disable` | `plugin` for a registry entry or `builtin` (`name`, `enabled`) for a built-in. |
| `plugin new` | `created` (`id`, `name`, `version`, `min_phux_version`, `dir`). |
| `plugin state-path` | `id`, `state_path`. |
| `plugin log` | `path`, `runs[]`. With `--startup`, only `logs[]` (`plugin_id`, `startup_id`, `path`, `tail`) alongside `schema_version`. |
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

`share pull` and `share push` have no successful copy receipt here: the
client refuses a success reply with no file body.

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
