---
group: build
order: 4
---

# Compatibility

Clients and servers with the same protocol major can connect even when their features differ.

Different majors fail with `VERSION_INCOMPATIBLE`. Check feature bits before
using an operation an older peer may lack.

## Commands of phux 1.x

These are gone. Each says so, and what to do instead:

| phux 1.x | phux 2.0 |
| --- | --- |
| `phux api`, `phux terminal`, `phux resource execution` | [`phux spawn --idempotency-key`](./durable-terminals.md) opens a terminal only once, and `phux resource wait` waits for its end. `phux --capabilities --json` lists what this phux does |
| `phux process` | `phux spawn -- COMMAND` runs a program in a terminal |
| `phux fleet` | [Another computer can start one command](./remote-reference.md#letting-another-computer-start-one-command) that you chose. `phux ls --all` shows what runs on the others |
| `--share-only` of `phux host ticket` and `phux host join` | `phux pair --only SHARE` prints a link to one [share](./share.md) |
| `phux pane link` | `phux://pane/@N`, with [the number of the pane](./targets.md) |
| `phux perf` | `phux status` and `phux doctor` |
| `phux doctor --reboot` | `phux restore --dry-run` |
| `phux agent doc` | `phux share create --here PATH` shows a file or a folder. A program shows its own with [a creator](./creators.md) |
| `phux agent tree` and `surface`: `open`, `publish` | [A creator](./creators.md) |
| `phux agent page mirror` | `phux spawn --app chrome --browser URL` |
| `phux agent respond-question`, `question-receipt` | `phux agent questions` and `phux agent answer` |

What these kept on disk stays where it is, untouched.

### Not in phux 2.0 yet

These say so, and `phux channel stable` goes back to phux 1.x, which has them:
[your 1.x sessions are as you left them](./recovery.md).

| Command | Was for |
| --- | --- |
| `phux credentials` | Handing 1Password secrets to one local command, once a person approved it |
| `--acp` of `phux launch` | [An agent without a terminal](./acp.md) |
| `phux agent display`, `phux agent app` without `--browser`, `mirror` of `phux agent tree` and `surface` | Programs with windows, and whole screens |

## Missions and projects of phux 1.x

[Missions](./organization.md#missions) and [projects](./projects.md) are made
anew. `phux mission import` brings the tasks that 1.x kept on this computer, and
leaves them there too. Projects say [what is other there](./projects.md#from-phux-1x).
Of missions, these did not come along:

| phux 1.x | phux 2.0 |
| --- | --- |
| A keeper that started the next task by itself, up to a limit | `phux mission start N`, by a person or an agent |
| A worktree for each task | `phux worktree new BRANCH`, then `mission start N -c FOLDER` |
| Stored states, revisions and operation ids of a task | What its block does is read from the block |
| `.phux/mission.toml`, `mission edit` | The words of a task stay as they were added; `drop` it and add another |

## A newer client, an older server

The older server answers what it does not know and keeps the connection:

| The client sends | The server answers |
| --- | --- |
| an unknown frame type | `ERROR` `UNSUPPORTED`, uncorrelated |
| an unknown command tag, or unknown value in a command body or JSON request | `COMMAND_RESULT` error `UNSUPPORTED` |
| an unknown value in a request frame (`SPAWN`, `MOVE`, metadata, `LIST_DIRECTORY`, `PATH_QUERY`) | `ERROR` `UNSUPPORTED` with the request id |
| an unknown value in any other frame (`INPUT_*`, `ATTACH`, resize, ...) | `ERROR` `UNSUPPORTED`, uncorrelated; nothing applied |
| unknown tagged fields, or bytes past a record's known tail | skipped |

- An unknown value is a type byte, tag, enum value, flag bit, or presence/
  boolean byte this build did not allocate. Presence and boolean bytes are
  strict (`0`/`1` only). Unknown modifier and role-policy bits are refused,
  never masked.
- Unreadable bytes (truncated field, bad length, invalid UTF-8/JSON where
  required) and any frame before `HELLO` close with `MALFORMED_MESSAGE`.
- `HELLO` always decodes: unknown color support reads as truecolor, unknown
  output mode as raw, unknown compression as none; a flag is set when its byte
  is nonzero; an over-cap limit clamps and zero takes the default.

Check the feature bit first; `UNSUPPORTED` only keeps a mistake from hanging a
request.

### Native agent limits

The `NATIVE_AGENT` request body is at most 16 KiB of JSON including the
envelope. Check [feature bits](./acp.md#native-agent-wire) first. A controller
accepts up to 32 pending commands and retains up to 1024 operation IDs
(including some refusals); a view shows up to 32 open questions with distinct
IDs.

Use a fresh nonzero operation ID per command. While an ID is retained, the
same command returns its recorded result and a different command with that ID
is refused. After a lost reply, follow the
[recovery instructions](./acp.md#answering-a-permission-question).

## A newer server, an older client

A server sends a new frame, event, enum value, or record shape only to a
client whose `HELLO` shows it knows it. It streams a resource only when the
client's `HELLO` `RESOURCE_KINDS` (`u64`, bit `1 << tag` per kind) lists it:

- A session `ATTACH` keeps an unlisted resource in the snapshot but neither
  subscribes nor bootstraps it. `ATTACH_RESOURCE` of one is refused
  `CODEC_UNAVAILABLE`; the connection stays. A client spawning/publishing one
  stays its producer but nothing streams; a Terminal spawn is refused
  `CODEC_UNAVAILABLE`.
- A kind tag of 64 or more is never streamed. A `HELLO` without the field
  reads as tags 0 to 4 (`Terminal` through `Document`).

A server compresses only bulk frames (`BOOTSTRAP_CHUNK`, `HISTORY_PAGE`),
never one that settles a request, so an older client can always find the type
byte of a reply it cannot read. A spawn breaking a per-kind rule is a
correlated refusal, never a closed connection.

Clients stay tolerant through `phux_protocol::wire::decode::newer_server_fallback`:

- Unknown tagged fields and record tails are skipped.
- An unreadable reply (`COMMAND_RESULT`, `METADATA_VALUE`, `METADATA_KEYS`,
  `DIRECTORY_LISTING`, `PATH_RESULTS`) settles its request as error `0`,
  `UNREADABLE_REPLY`. An unreadable `RESOURCE_SPAWNED` or `RESOURCE_MOVED`
  settles as an `Unknown` result. Either is outcome unknown, never refused:
  the request may have taken effect, so never resend input or prompts.
- An unreadable `ATTACHED` or `ATTACH_READY` ends the connection with a
  protocol error. Any other frame with an unknown value is skipped with a
  warning.
- Unknown spawn/move errors and tombstone, history, and rejection reasons
  decode as `Unknown` (wire value `255` in a reason, never encoded by a
  client). A tombstoned stream reads as released.
- Unknown organization states, outcomes, lifetimes, exit policies, a
  `NATIVE_AGENT_RESULT` disposition, close/detach reasons, error codes, and
  agent events read as `Unknown`; the rest of the frame decodes.
- An unknown path status reads as truncated; a path row of unknown kind is
  dropped and marks the answer truncated.

Only malformed bytes close the connection. A `HELLO_OK` or `BOOTSTRAP_BEGIN`
naming an output mode, Terminal profile, or engine codec the client did not
offer is malformed. An unknown `BOOTSTRAP_BEGIN` codec decodes as `Unknown`:
on an unknown-kind or document resource, the client refuses that one resource
and carries on; on a Terminal or AgentSession it is malformed.

## Federation

A hub's satellite link is a 1.x client. A frame it cannot read is logged and
skipped, never relayed; a relayed request it answered settles as unknown
outcome (spawn/move result tag `255`, else `UNREADABLE_REPLY`). An uncorrelated
satellite `ERROR` keeps the link; malformed bytes end it. A hub relays a
command only to a satellite advertising its feature, else
`UNSUPPORTED_SATELLITE_ROUTE`.

## Session layouts

A session's layout is its arrangement record, read/written with organization
commands. The TUI refuses to attach without `ORGANIZATION`. The server no
longer translates the old `phux.tui.layout/v1/<session-id>` metadata key: it
is opaque metadata, deleted with its session.

## Making a change compatible

- A new resource kind is a new kind tag; `RESOURCE_KINDS` lists exactly the
  kinds a client decodes. A new codec for an existing kind needs client
  advertisement at `HELLO` or a feature bit.
- New behavior ships behind a feature bit in
  [`server_features/ext.rs`](../crates/phux-protocol/src/caps/server_features/ext.rs);
  the original word is frozen and shipped bits are never withdrawn/repointed.
  A new request is a `COMMAND` sub-tag so refusal is correlated.
- Grow positional records only at the tail; non-final records carry `u32`
  length; mid-record optionals carry `0`/`1` presence bytes, never inferred.
- Ids and leaves are frozen: new shape = new tag, new enum value = new number,
  retired field id never reused. `255` is reserved in reason enums and
  spawn/move result tags for "unknown". Fixed-size fields grow via a new field
  id. `wire_type` is always `4`.
- Syntax and limits an older peer validates are part of 1.0: absolute POSIX
  paths in `PATH_RESULTS`, arrangements naming a session/workspace, and count
  caps (path results, directory entries, batches, arrangements,
  `APPLY_INPUT`). Changing one needs a feature bit gating the larger answer.
- Servers decode JSON requests strictly; clients skip unknown JSON fields and
  fold unknown enum values to `unknown`.
- Say in the PR what an older client sees and what an older server does.
  Probes: the codec's
  [wire contract](../crates/phux-protocol/tests/it/wire_contract)
  (`newer_server.rs`, `tail_extension.rs`).

## Persisted formats

Files are readable by newer builds and older ones after rollback. Field and
variant names are the format: keep a renamed field's stored name with
`#[serde(rename)]` (a rename on `#[serde(default)]` silently loses the value).
Named-field formats are held to append-only release fixtures (`phux-frozen`, in
`crates/<crate>/tests/fixtures/frozen/<format>/`;
`tools/src/policy/frozen-fixtures.test.ts` refuses edits). Release the new
shape with `PHUX_BLESS_FROZEN=<format>` and give every new field a value by
hand; the check fails if a released fixture loses a value, the newest differs
from this build, or a field is left empty.

The organization store and the upgrade blob are written from their own types
(`org_store/v1/` and `upgrade/blob/v1.rs` in `phux-server`), so other crates may
rename theirs. A sweeping rename must leave those files alone.

## MCP pane results

Successful [foreground calls](./agents.md#mcp) return one object. V is
`schema_version`; — means absent; `?` optional.

| Tool | V | Fields |
| --- | --- | --- |
| `phux_ls` | 4 | `hosts`, `hosts_complete`, `resources`, `sessions`, `terminals`, `unreachable` |
| `phux_snapshot` | 3 | Numeric `pane`, `cols`, `rows`, `cursor`, `lines`, `scrollback`, `cells?`, `rendered?`, `rendered_error?`, `soft_wrap?`, `title?`, `truncated?`, `truncated_reason?` |
| `phux_watch` | 3 | `events[]` in push order, `count` |
| `phux_wait` | 3 | `outcome` (`met`/`timed_out`), `polls`, and the last screen's `phux_snapshot` fields |
| `phux_send_keys`, `phux_paste` | 1 | `sent`, `pane`, `terminal_id`, `terminal_ids`, `events`, `resource_id?`; paste adds `untrusted` |
| `phux_upload` | 1 | `receipt` |
| `phux_run` | 1 | `command`, `duration_ms`, `exit_code`, `output`, `truncated` |
| `phux_new` | 1 | `session`, `terminal_id`, `resource_id?` |
| `phux_kill`, `phux_app_close` | 1 | `target`, `members?`, `killed: true`, `accepted: true`, `end_observed: false` |
| `phux_detach` | 1 | `session` (null for all), `detached` (count) |
| `phux_ask` | 1 | `event`, `id`, `question`, `suggestions`, `elapsed_seconds`, `terminal`, `resource_id?`, `surface?`, `answer?` |
| `phux_launch` | 1 | `integrations[]` for a list; else `integration`, `plugin`, `argv`, `terminal_id`, `resource_id?` |

A close acknowledges the request; wait separately for exit.

## Audit results

`phux audit tail --json` prints the last 20 matching records, oldest first.
`--since-seq N` selects `seq >= N` before `-n` limits; resume at the next
sequence number and check for gaps (retry with larger `-n` before advancing if
the first result is later than expected). `-n 0 -f` skips backlog and follows
new records. Both modes skip malformed lines. `phux audit verify --json`
checks the log.

| Field | Value |
| --- | --- |
| `v`, `seq`, `ts`, `host` | Version 1, zero-based sequence across rotations, UTC timestamp with ms, writing host |
| `actor` | `transport` (`local`, `quic`, `wss`, `ssh`), nullable `credential`, `principal`, `subject`, `on_behalf_of` |
| `kind`, `action`, `target`, `detail` | Event type, action, nullable target, event-specific JSON |
| `outcome` | `allowed`, `denied`, `held`, `approved`, `rejected` |
| `prev`, `hash`, `sig` | Previous hash (64 zeros at genesis), hex digest, base64 signature; renderer omits empty `hash`/`sig` |

`kind`: `connection.open`, `connection.close`, `connection.refused`,
`command`, `command.refused`, `command.summary`, `approval.held`,
`approval.decided`, `credential.added`, `credential.removed`, `file.get`,
`file.put`, `input.lease`, `forward.open`, `forward.close`, `forward.listen`,
`forward.stop`, `forward.agent.offer`, `forward.agent.sign`, `clipboard.read`,
`open_url`.

Verification returns `schema_version: 1`, `dir`, `ok`, `records`, nullable
`first_seq`/`last_seq`, `from_genesis`, and `failure`. Rotation may drop the
log's beginning. Success has `failure: null`; a broken chain exits 1 with
`ok: false` and the first failure's `file`, one-based `line`, nullable `seq`,
and `reason`. I/O refusal writes stderr and exits 1.

## Diagnostic results

`phux doctor --json` writes a version 1 report even when a local check fails.
Read stdout on exit 1: `failed` counts failures and `ok` is true when zero.
`checks[]` rows have `name`, `status` (`pass`/`warn`/`fail`), `detail`,
`hint`; warnings are not failures. Both local and remote reports contain
`checklist`; a successful remote query returns only `schema_version: 1`,
`host`, and `checklist` (exit reports query success; inspect items separately).
Checklist v1 items have `id`, `title`, `status` (`ok`/`off`/`waiting`/
`unknown`), `reason`, nullable `fix_command`, `fix_action`; only
`notifications` adds `push_devices` (defaults `[]` when unavailable).

### Server permissions

`phux server permissions --json` queries a running server over its local Unix
socket. `executable`, `responsible_path`, `bundle` can be null. Each
`permissions[]` row pairs `service` (`full_disk_access`, `screen_recording`,
`accessibility`) with `status` and `at_start` (null until recorded); values
are `granted`, `denied`, `not_determined`, `unknown`. Outside macOS probes
return `unknown`.

On macOS `--open SERVICE` works without a running server and returns `service`,
`url`, `opened`, nullable `path`. Exit 0 means Settings opened; check again to
confirm the grant. Failure to open returns `opened: false`, exit 1. Other
platforms reject `--open` with exit 2.

## Update result

`phux channel --json` checks the selected channel like `phux update --check
--json`; supplying a channel requests an install. Both return `schema_version:
2` on success.

| Field | Value |
| --- | --- |
| `action` | `checked`, `up-to-date`, `planned` (dry run), `installed`, `rolled-back` |
| `channel`, `current_version`, `current_sha`, `current_label` | Selected feed and installed build; SHA nullable |
| `from`, `to` | `from` is `current_label`; `to` is `target_label` for `installed`/`rolled-back`, else `current_label` |
| `latest_version`, `latest_sha`, `target_version`, `target_label` | Feed/target ids; no feed entry falls back to target tag for `latest_version`; `latest_sha` only for `next` with an entry |
| `update_available` | True only for an upgrade (downgrade false) |
| `install` | `source`, `executable`, `mutable`, nullable `native_command` |
| `platform`, `protocol` | `platform.target`; `protocol.current` `major.minor`, `protocol.target` null unless feed matches target |
| `artifact` | `archive`, `archive_url`, `checksum_url`, `signature_url`, `sha256` for `planned`/`installed`; else null |
| `binaries`, `backup` | Binary names and nullable backup path |
| `servers` | Each server of this installation, 1.x and 2.0 and of every profile: `socket`, `result` and `detail`. `current` runs the installed phux already; `behind` runs another one and was not asked (`--check`); `other_installation` runs the program in `detail`, null if nobody can tell, and is left alone; the rest as below. With `up-to-date`, one that is behind is upgraded |
| `server_handoff` | `result` (`upgrading`, `no_server`, `skipped`, `refused`, `failed`) and `detail` of the first of them that was asked; else null. Check on exit 0. |
| `desktop` | For an installed Phux Blood on the blood channel: `result` (`updated`, `current`, `failed`; `available` with `--check`, its short commit in `detail`) and `detail`; else null. Check on exit 0. |
| `path_shadowed_by` | First `phux` on `PATH` if it resolves to a different file from the release install; else null |

Only `direct-release` is mutable. Other sources allow `--check` but refuse
even `--dry-run` before fetching (exit 2): `nix` → `update_immutable_store`;
`homebrew`/`cargo`/`mise`/`pacman`/`apt`/`dnf` → `update_package_managed`; `unknown`
→ `update_source_unsupported`. `native_command` is null for `direct-release`
and `unknown`.

Other errors: exit 2 for `update_invalid_tag`/`update_unsupported_platform`;
exit 1 for `update_fetch_failed`, `update_checksum_invalid`,
`update_checksum_mismatch`, `update_signature_invalid`,
`update_archive_rejected`, `update_install_failed`, `update_no_backup`,
`internal_error`, `json_serialize`, or the downgrade refusal. A check gives up
after 10 seconds when GitHub does not answer; the error's `message` then names
the installed build and its channel. On `next`
and `blood`, packaging writes the commit and up to 512 before it into the finished program; a
known ancestor gives `update_available: false` on check and
`update_downgrade_refused` (exit 1) on install; another SHA is an upgrade.
`--version` pins stable tags and cannot combine with `--channel next` or `blood`.

## Upgrade result

`phux upgrade --json` returns `schema_version: 1`, `result: "upgrading"`,
`socket`, `previous_version` (the server's version before the restart) and
`version` (the version serving after it). Either is null when the server did
not answer `whoami` in time.

An upgrade keeps each pane's tags, links and notes. 0.188.0 and older never
handed them over, so the upgrade away from one of those loses them, once: set
them again afterwards.

## Session archive JSON

`phux archive export` writes `schema_version: 3` to stdout or atomically
replaces the `-o` file. Check stderr for incomplete views. Archives are
private: a native agent recipe includes its command.

| Object | Exported fields |
| --- | --- |
| Root | `schema_version`, `sessions[]` |
| Session | `name`, `active`, `windows[]`; optional `cwd`, `host`, `project`, `project_link` |
| Window | `name`, `active`, `panes[]`; optional `layout` |
| Layout | `kind: "pane"` with zero-based `pane` index, or `kind: "split"` with `dir` (`horizontal`/`vertical`), `ratio`, children `left`/`right` |
| Pane | `active`, `cols`, `rows`; optional `title`, `cwd`, and either `agent_session` or `native_launch` |
| `agent_session` | `plugin_id`, `integration_id`, `native_id` |
| `native_launch` | `backend`, `provider`, `command[]`, nullable `cwd`, `native_id`; export sets `session` to `""`, `env` to `{}`, `guardian`/`guardian_key`/`guardian_expected` to null |

The importer accepts versions 1–3; names must be unique and nonblank.
`agent_session` requires v2+, `native_launch` requires v3 and excludes pane
`command`, `agent_session`, and source guardian bindings. An ordinary pane can
supply `command[]` and a string-map `env` on import (export omits both);
sessions can supply `command[]` too. `--plan` reads a file path, so use
`/dev/stdin` on Unix; ordinary import accepts `-` for stdin.

```sh
printf '%s\n' '{"schema_version":3,"sessions":[{"name":"example"}]}' |
  phux archive import --plan --json /dev/stdin
```

The plan lists all sessions (each session's `cwd` or focused pane directory).
Import skips existing names and creates dormant records; review launch details
before `phux restore`.

## Deprecating a CLI spelling

A renamed verb/flag keeps its old spelling for at least one full release as a
hidden alias running the replacement, printing one stderr warning naming the
replacement (none under `--json`), absent from `--help` and completions.
`no_unregistered_hidden_cli_surface` in `crates/phux/src/tests/aliases.rs`
fails on any other hidden verb/flag. The next deprecation restores the
deprecation table, reference page, and audit from `git show d4d856229^`.
