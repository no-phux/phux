---
group: build
order: 4
---

# Compatibility

The rules that let any 1.x client work with any 1.x server and keep files on
disk readable across upgrades and rollbacks. Design for a new client against
a much older server. Peers compare protocol majors only and refuse another
with `VERSION_INCOMPATIBLE`; what a peer can do is its feature bits.

## A newer client, an older server

The older server answers what it does not know and keeps the connection:

| The client sends | The server answers |
| --- | --- |
| an unknown frame type | `ERROR` `UNSUPPORTED`, uncorrelated |
| an unknown command tag, or an unknown value in a command body or JSON request | `COMMAND_RESULT` error `UNSUPPORTED` |
| an unknown value in a request frame (`SPAWN`, `MOVE`, metadata, `LIST_DIRECTORY`, `PATH_QUERY`) | `ERROR` `UNSUPPORTED` with the request id |
| an unknown value in any other frame (`INPUT_*`, `ATTACH`, resize, ...) | `ERROR` `UNSUPPORTED`, uncorrelated; nothing applied |
| unknown tagged fields, or bytes past a record's known tail | skipped |

- An unknown value is a type byte, tag, enum value, flag bit, or presence or
  boolean byte this build did not allocate. Presence and boolean bytes are
  strict: only `0` and `1` are known.
- Unknown modifier and role-policy bits are refused, never masked.
- Unreadable bytes (truncated field, bad length, invalid UTF-8 or JSON where
  required) and any frame before `HELLO` close the connection with
  `MALFORMED_MESSAGE`.
- `HELLO` always decodes: unknown color support reads as truecolor, an
  unknown output mode as raw, an unknown compression as none; a flag is set
  when its byte is nonzero; an over-cap limit is clamped and a zero limit
  takes the default.

A client checks the feature bit first; `UNSUPPORTED` only keeps a mistake
from hanging a request.

### Native agent limits

The `NATIVE_AGENT` request body is at most 16 KiB of JSON, including the
envelope. Check the [feature bits](./acp.md#native-agent-wire) first.
A controller accepts up to 32 pending commands and retains up to 1024
operation IDs, including some refusals. A view can show up to 32 open
questions with distinct IDs.

Use a fresh nonzero operation ID for each command. While the controller
retains an ID, the same command returns its recorded result and a different
command with that ID is refused. After a lost reply, follow the
[recovery instructions](./acp.md#answering-a-permission-question) for answers.

## A newer server, an older client

A server sends a new frame, event, enum value, or record shape only to a
client whose `HELLO` shows it knows it. It streams a resource only to a client
whose `HELLO` `RESOURCE_KINDS` (`u64`, bit `1 << tag` per kind) lists that
kind:

- A session `ATTACH` keeps an unlisted resource in the snapshot but neither
  subscribes nor bootstraps it. `ATTACH_RESOURCE` of one is refused
  `CODEC_UNAVAILABLE`; the connection stays.
- A client that spawns or publishes one stays its producer, but nothing of
  it is streamed. A Terminal spawn is refused `CODEC_UNAVAILABLE`.
- A kind tag of 64 or more is never streamed.
- A `HELLO` without the field reads as tags 0 to 4 (`Terminal` through
  `Document`).

A server compresses only bulk frames (`BOOTSTRAP_CHUNK`, `HISTORY_PAGE`),
never one that settles a request, so an older client can always find the
type byte of a reply it cannot read. A spawn that breaks a per-kind rule is
a correlated refusal, never a closed connection.

Clients stay tolerant anyway, through
`phux_protocol::wire::decode::newer_server_fallback`:

- Unknown tagged fields and record tails are skipped.
- An unreadable reply (`COMMAND_RESULT`, `METADATA_VALUE`, `METADATA_KEYS`,
  `DIRECTORY_LISTING`, `PATH_RESULTS`) settles its request as error `0`,
  `UNREADABLE_REPLY`. An unreadable `RESOURCE_SPAWNED` or `RESOURCE_MOVED`
  settles as an `Unknown` result. Either is outcome unknown, never refused:
  the request may have taken effect, so input and prompts are not resent.
- An unreadable `ATTACHED` or `ATTACH_READY` ends the connection with a
  protocol error.
- Any other frame with an unknown value is skipped with a warning.
- Unknown spawn and move errors, and tombstone, history, and rejection
  reasons, decode as `Unknown` (a reason as wire value `255`, never encoded by
  a client). A tombstoned stream reads as released.
- Unknown organization states, outcomes, lifetimes, and exit policies, a
  `NATIVE_AGENT_RESULT` disposition, close and detach reasons, error codes,
  and agent events read as `Unknown`; the rest of the frame decodes.
- An unknown path status reads as truncated; a path row of unknown kind is
  dropped and marks the answer truncated.

Only malformed bytes close the connection. A `HELLO_OK` or `BOOTSTRAP_BEGIN`
naming an output mode, Terminal profile, or engine codec the client did not
offer is malformed. An unknown `BOOTSTRAP_BEGIN` codec decodes as `Unknown`:
on a resource of unknown kind or a document kind, the client refuses that one
resource and carries on; on a Terminal or AgentSession it is malformed.

## Federation

A hub's satellite link is a 1.x client. A frame it cannot read is logged and
skipped, never relayed; a relayed request it answered settles as unknown
outcome (spawn and move result tag `255`, else `UNREADABLE_REPLY`). An
uncorrelated satellite `ERROR` keeps the link; malformed bytes end it. A hub
relays a command only to a satellite advertising its feature, else
`UNSUPPORTED_SATELLITE_ROUTE`.

## Session layouts

A session's layout is its arrangement record, read and written with the
organization commands. The TUI refuses to attach to a server that does not
advertise `ORGANIZATION`. The server no longer translates the old
`phux.tui.layout/v1/<session-id>` metadata key: it is opaque metadata, like
any other layout-family key, and is deleted with its session.

## Making a change compatible

- A new resource kind is a new kind tag. A client lists in `RESOURCE_KINDS`
  exactly the kinds it decodes.
- A new codec for an existing kind is not covered by `RESOURCE_KINDS`. Send
  it only to a client that offers it at `HELLO`, or behind a feature bit.
- Ship new behavior behind a feature bit in
  [`server_features/ext.rs`](../crates/phux-protocol/src/caps/server_features/ext.rs);
  the original word is frozen. A shipped bit is never withdrawn or
  repointed.
- A new request is a `COMMAND` sub-tag, so the refusal is correlated.
- Grow a positional record only at its tail. A non-final record carries a
  `u32` length. A mid-record optional carries a presence byte (`0` absent,
  `1` present); never infer presence from remaining bytes.
- Ids and leaves are frozen. A new shape is a new tag, a new enum value a new
  number, and a retired field id is never reused. Value `255` is reserved in
  reason enums and spawn and move result tags for "unknown". A fixed-size
  field grows through a new field id. `wire_type` is always `4`.
- Syntax and limits an older peer validates are part of 1.0: absolute POSIX
  paths in `PATH_RESULTS`, arrangements naming a session or workspace, and
  count caps (path results, directory entries, batches, arrangements,
  `APPLY_INPUT`). Changing one needs a feature bit, and the newer peer sends
  more only when the other side advertises it.
- Servers decode JSON requests strictly, so an older one refuses an unknown
  op or field. Clients skip unknown JSON fields and fold unknown enum values
  to `unknown`.
- Say in the PR what an older client sees and what an older server does.
  Probes: the server's `newer_client*.rs` in
  [`tests/protocol`](../crates/phux-server/tests/protocol) and the codec's
  [wire contract](../crates/phux-protocol/tests/it/wire_contract)
  (`newer_server.rs`, `tail_extension.rs`).

## Persisted formats

Files on disk are read by newer builds, and by older ones after a rollback.
Field and variant names are the format: keep a renamed field's stored name
with `#[serde(rename)]`, since on a `#[serde(default)]` field a rename loses
the value silently. Formats with named fields are held to append-only
fixtures frozen from releases (`phux-frozen`, in
`crates/<crate>/tests/fixtures/frozen/<format>/`;
`tools/src/policy/frozen-fixtures.test.ts` refuses edits). A check fails when a
released fixture loses a value or the newest differs from what this build
writes or leaves a field empty. To freeze a change, run the test with
`PHUX_BLESS_FROZEN=<format>` and give every new field a value by hand.

## MCP pane results

Successful [foreground calls](./agents.md#mcp) return one object.
V is `schema_version`; — means absent. `?` marks an optional field.

| Tool | V | Fields |
| --- | --- | --- |
| `phux_ls` | 4 | `hosts`, `hosts_complete`, `resources`, `sessions`, `terminals`, `unreachable` |
| `phux_snapshot` | 3 | Numeric `pane`, `cols`, `rows`, `cursor`, `lines`, `scrollback`, `cells?`, `rendered?`, `rendered_error?`, `soft_wrap?`, `title?`, `truncated?`, `truncated_reason?` |
| `phux_watch` | 3 | `events[]` in push order, `count` |
| `phux_wait` | — | `outcome` (`met` or `timed_out`), `polls` |
| `phux_send_keys`, `phux_paste` | — | `sent`, `pane`, `resource_id?`; paste adds `untrusted` |
| `phux_upload` | 1 | `receipt` |
| `phux_run` | 1 | `command`, `duration_ms`, `exit_code`, `output`, `truncated` |
| `phux_new` | 1 | `session`, `terminal_id`, `resource_id?` |
| `phux_kill`, `phux_app_close` | 1 | `target`, `members?`, `killed: true`, `accepted: true`, `end_observed: false` |
| `phux_detach` | 1 | `session` (null for all), `detached` (count) |
| `phux_ask` | 1 | `event`, `id`, `question`, `suggestions`, `elapsed_seconds`, `terminal`, `resource_id?` |
| `phux_launch` | 1 | `integrations[]` for a list; otherwise `integration`, `plugin`, `argv`, `terminal_id`, `resource_id?` |

A close acknowledges the request. Wait separately for exit.

## Audit results

`phux audit tail --json` prints the last 20 matching records by default,
oldest first, one per line. `--since-seq N` selects `seq >= N` before
`-n` limits the result. To resume, request the next sequence number and
check for gaps. If the first result is later than expected, retry with
a larger `-n` before advancing the cursor. `-n 0 -f` skips the backlog
and follows new records. Both modes skip malformed lines. Check the log
with `phux audit verify --json`.

| Field | Value |
| --- | --- |
| `v`, `seq`, `ts`, `host` | Version 1, zero-based sequence across rotations, UTC timestamp with milliseconds, writing host. |
| `actor` | `transport` (`local`, `quic`, `wss`, `ssh`) and nullable `credential`, `principal`, `subject`, `on_behalf_of`. |
| `kind`, `action`, `target`, `detail` | Event type, action name, nullable target and event-specific JSON. |
| `outcome` | `allowed`, `denied`, `held`, `approved`, `rejected`. |
| `prev`, `hash`, `sig` | Previous hash (64 zeros at genesis), hex digest and base64 signature. The renderer omits empty `hash` and `sig`. |

`kind` values: `connection.open`, `connection.close`, `connection.refused`,
`command`, `command.refused`, `approval.held`, `approval.decided`,
`credential.added`, `credential.removed`, `file.get`, `file.put`,
`input.lease`, `forward.open`, `forward.close`, `forward.listen`,
`forward.stop`, `forward.agent.offer`, `forward.agent.sign`,
`clipboard.read`, `open_url`.

Verification returns `schema_version: 1`, `dir`, `ok`, `records` (verified
count), nullable `first_seq` and `last_seq`, `from_genesis` and `failure`.
Rotation can remove the beginning of a valid log. On success `failure`
is null. A broken chain exits 1 with `ok: false` and the first failure's
`file`, one-based `line`, nullable `seq` and `reason`. An I/O refusal
instead writes the error to stderr and exits 1.

## Performance results

`phux perf --json` returns `schema_version: 1`, `role`, `pid`,
`captured_unix_ms`, `uptime_ms`, nullable `process` and `metrics[]`.
Optional fields are `rss_bytes` (current), `stream_diagnostics` and `alloc`.

| Object | Fields |
| --- | --- |
| `process` | `cpu_user_us`, `cpu_system_us`, `max_rss_bytes` (peak), `voluntary_ctx_switches`, `involuntary_ctx_switches`. |
| `alloc` | `allocs`, `alloc_bytes`, `frees`, `live_bytes`, `peak_bytes`. |
| `metrics[]` | `name`, `unit` (`micros`, `bytes`, `count`), `kind` and `value`. Counters (`counter`) and gauges (`gauge`) use unsigned integers. A `histogram` has `count`, `sum`, `min`, `max`, `buckets[]` (`idx`, `count`). |

`--watch` samples once before printing. Each subsequent line covers an
interval (minimum 100 ms): `uptime_ms` is elapsed time, counters and
histograms cover that interval, and gauges retain their latest values.

`perf alloc` returns booleans `alloc` and `installed`. `perf trace`
accepts durations greater than zero through 600 seconds. It returns
`path`, `events`, `dropped`, `duration_ms` and, after copying, `out`.
Both commands require server support for `PERF_CONTROL`.

## Diagnostic results

`phux doctor --json` writes a version 1 report even when a local check
fails. Read stdout on exit 1: `failed` counts failures and `ok` is true
when that count is zero. Each `checks[]` row has `name`, `status` (`pass`,
`warn`, `fail`), `detail` and `hint`. Warnings do not count as failures.

Both local and remote reports contain `checklist`. A successful remote
query returns only `schema_version: 1`, `host` and `checklist`. Its exit
code reports whether the query succeeded. Inspect the items separately.

The version 1 checklist has `items[]` with `id`, `title`, `status` (`ok`,
`off`, `waiting`, `unknown`), `reason` and nullable `fix_command` and
`fix_action`. Only `notifications` adds `push_devices`, an array of device
IDs that defaults to `[]` when unavailable.

### Server permissions

`phux server permissions --json` queries a running server over its local
Unix socket. `executable`, `responsible_path` and `bundle` can be null.
Each `permissions[]` row pairs a `service` (`full_disk_access`,
`screen_recording`, `accessibility`) with its current `status` and
`at_start` (null until recorded). Values are `granted`, `denied`,
`not_determined` or `unknown`. Outside macOS the probes return `unknown`.

On macOS `--open SERVICE` works even without a running server. The result
has `service`, `url`, `opened` and nullable `path`. Exit 0 means Settings
opened; check the report again to confirm the grant. Failure to open
Settings returns `opened: false` and exit 1. Other platforms reject `--open`
with exit 2.

## Update result

`phux channel --json` checks the selected channel like `phux update --check --json`.
Supplying a channel to `phux channel` requests an install. Both commands
return `schema_version: 2` on success.

| Field | Value |
| --- | --- |
| `action` | `checked`, `up-to-date`, `planned` (dry run), `installed` or `rolled-back`. |
| `channel`, `current_version`, `current_sha`, `current_label` | Selected feed and installed build. The SHA can be null. |
| `from`, `to` | `from` is `current_label`. `to` is `target_label` for `installed` and `rolled-back`, otherwise `current_label`. |
| `latest_version`, `latest_sha`, `target_version`, `target_label` | Feed and target identifiers. Without a feed entry, `latest_version` falls back to the target tag. `latest_sha` is null unless the feed is `next` and has an entry. |
| `update_available` | True only for an upgrade. A downgrade also reports false. |
| `install` | `source`, `executable` path, `mutable` boolean and nullable `native_command` (instructions, possibly multiline). |
| `platform`, `protocol` | `platform.target` identifies the host build. `protocol.current` is `major.minor`; `protocol.target` is null unless the feed entry matches the target build. |
| `artifact` | `archive`, `archive_url`, `checksum_url`, `signature_url`, `sha256` for `planned` and `installed`; otherwise null. |
| `binaries`, `backup` | Array of binary names and nullable backup path. |
| `server_handoff` | For `installed` and `rolled-back`, `result` (`upgrading`, `no_server`, `skipped`, `refused`, `failed`) and `detail` (null except on refusal or failure). Otherwise null. Check this even on exit 0. |
| `path_shadowed_by` | First executable `phux` on `PATH` if it resolves to a different file from the direct release install; otherwise null. |

Only `direct-release` is mutable. Other sources allow `--check` but refuse
even `--dry-run` before fetching (exit 2): `nix` → `update_immutable_store`;
`homebrew`, `cargo`, `pacman`, `apt`, `dnf` → `update_package_managed`;
`unknown` → `update_source_unsupported`. `native_command` is null for
`direct-release` and `unknown`.

Other updater errors: exit 2 for `update_invalid_tag` or
`update_unsupported_platform`; exit 1 for `update_fetch_failed`,
`update_checksum_invalid`, `update_checksum_mismatch`, `update_signature_invalid`,
`update_archive_rejected`, `update_install_failed`, `update_no_backup`,
`internal_error`, `json_serialize` or the downgrade refusal below.

For `next` to `next`, packaging embeds up to 512 ancestor SHAs via
`PHUX_NEXT_ANCESTORS` at build time. A known ancestor yields
`update_available: false` on check and `update_downgrade_refused` (exit 1)
on install. A different SHA outside that list counts as an upgrade.
`--version` pins stable tags and cannot be used with `--channel next`.

## Session archive JSON

`phux archive export` writes a `schema_version: 3` document to stdout
or replaces the `-o` file atomically. Check stderr for incomplete views.
Treat archives as private: a native agent recipe includes its command.

| Object | Exported fields |
| --- | --- |
| Root | `schema_version`, `sessions[]` |
| Session | `name`, `active`, `windows[]`; optional `cwd`, `host`, `project`, `project_link` |
| Window | `name`, `active`, `panes[]`; optional `layout` |
| Layout | `kind: "pane"` with zero-based `pane` index, or `kind: "split"` with `dir` (`horizontal` or `vertical`), `ratio` and child nodes `left` and `right` |
| Pane | `active`, `cols`, `rows`; optional `title`, `cwd` and either `agent_session` or `native_launch` |
| `agent_session` | `plugin_id`, `integration_id`, `native_id` |
| `native_launch` | `backend`, `provider`, `command[]`, nullable `cwd` and `native_id`. Export sets `session` to `""`, `env` to `{}` and `guardian`, `guardian_key`, `guardian_expected` to null. |

The importer accepts versions 1–3. Session names must be unique and
nonblank. `agent_session` requires v2 or later. `native_launch` requires
v3 and excludes pane `command`, `agent_session` and source guardian
bindings. An ordinary pane can supply `command[]` and a string map
`env` on import; the snapshot exporter omits both. Sessions can also
supply `command[]` on import.

Preview a minimal archive without contacting a server. `--plan` reads
a file path, so use `/dev/stdin` on Unix. Ordinary import accepts `-`
for standard input.

```sh
printf '%s\n' '{"schema_version":3,"sessions":[{"name":"example"}]}' |
  phux archive import --plan --json /dev/stdin
```

The plan lists all sessions, using each session's `cwd` or the focused
pane's directory. Import skips existing names and creates dormant records.
Review the launch details before `phux restore`.

## Deprecating a CLI spelling

A renamed verb or flag keeps its old spelling for at least one full release
as a hidden alias that runs the replacement. The alias prints one stderr
warning naming the replacement (none under `--json`) and is absent from
`--help` and shell completions. `no_unregistered_hidden_cli_surface` in
`crates/phux/src/tests/aliases.rs` fails on any other hidden verb or flag.
The next deprecation restores the deprecation table, its reference page, and its audit
from `git show d4d856229^` (`crates/phux/src/deprecations.rs`,
`crates/phux/src/refdocs/deprecations.rs`,
`crates/phux/tests/configuration/deprecated_aliases.rs`).
