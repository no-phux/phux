---
group: automate
order: 6
nav: CLI results
---

# CLI results

Fields returned by session, pane, execution and host commands.

Arguments are in the [CLI reference](./reference/cli.md). Agents, mail,
claims, chat, missions, shares, configuration, plugins and Lua are in
[JSON results](./json-results.md). Read stdout separately from
[errors on stderr](./scripting.md#json-output-and-errors).

## Sessions, panes and input

These `--json` results include `schema_version: 1`. A nonzero exit can
still return a receipt on stdout.

| Command | Fields |
| --- | --- |
| `server --ensure` | `running: true`, `socket`, `cli_version`, `server_log`, `disposition` (`reused`, `joined`, `supervised_started`, `daemon_started`) |
| `status` | `running: true`, `pid`, `socket`, `since_unix_secs`, `protocol` and `client_protocol` (`major`, `minor`, `patch`), `server_version`, `client_version`, `features`, `clients`, `sessions[]` (`name`, `windows`, `attached_clients`), `satellite_terminals`, `unreachable`, `keep_awake`, `machine_policy`, `hub`, `unit_hub`, `remote_listeners`, `logs` (`server`, `client_dir`). No server: `running: false`, `socket`, `error` (`code`, `message`), `remedy` on stdout, exit 1. |
| `new` | `session`, `terminal_id`. With `--empty`, `terminal_id` is null and `empty` and `keep_empty` are true. |
| `spawn` | `terminal_id`, `satellite` (null locally), `replayed`. A fresh app launch adds `documents[]` (`id`, `kind`, `parent`, `name`, `producer`, `control`). |
| `launch --list` | `integrations[]` (`integration`, `plugin`, `display_name`, `kind`, `agent_kind`, `native`, `native_available`, `native_detail`) |
| `launch --print` | `integration`, `plugin`, `cwd`, `working_directory`, `argv`, `native` (null or `backend` and `provider`) |
| `launch` | PTY: `terminal_id`, `integration`, `plugin`, `argv`. Native: `terminal_id`, `agent_session_id`, `activation`, `integration`, `native: true`, `ready: false`. |
| `run` | `command`, `exit_code`, `output`, `duration_ms`, `truncated`. Output combines both streams; truncation means the start marker fell outside the capture. A completed command returns its code (255 outside 0–255). A phux timeout exits 125 with `timed_out` on stderr. Check `error.recovery.next_action` before retrying. |
| `send-keys`, `paste` | `sent: true`, `terminal_id` (first), `terminal_ids[]`, `events` per pane. Satellite IDs are null. With `--when-quiet`, `server_too_old` exits 2 and `timed_out` exits 124. Earlier panes in a tag can already have received input; reconcile unknown delivery before retrying. |
| `resize` | `terminal_id` (null for a satellite), `requested` and `applied` (each `cols`, `rows`), `held`. A size mismatch prints the receipt with `held: false` and exits 1. |
| `take`, `give` | `terminal_id` (null for a satellite), `held`, `ttl_secs` (null on release or without a positive TTL) |
| `signal` | `target`, `signal`, `delivered: true` |
| `kill` | `target`, `killed` (nullable), `accepted: true`, `end_observed: false`. Acceptance alone cannot establish process exit. |
| `rename` | `session` (new name), `renamed_from` |
| `detach` | `session`, `detached` (count) |
| `ask` | `event: "asked"`, `terminal`, `id`, `question`, `suggestions[]`, nullable `elapsed_seconds`, `surface?`. [Limits](./building.md#read-and-answer-asks). |
| `approvals`; `approve`, `deny` | [Records](./agents.md#approval-records) and decisions. |
| `upload` | `receipt` (`terminal_id`, `transfer_id`, `outcome`, `path`, `code`, `message`). `completed` proves retention. `refused` and `unknown` exit 1. Never automatically retry uncertain delivery. |
| `download` | `receipt` (`host`, `remote_path`, `local_path`, `bytes`, `outcome`, `code`, `message`). `completed` proves verification; `refused` exits 1. |

## Inventory and observation

| Command | `schema_version` | Fields |
| --- | --- | --- |
| `runtime-info` | 1 | `binary`, `version`, `protocol` (`major`, `minor`, `patch`), `capabilities[]` |
| `version` | 1 | `client` and `server`, each with `version` and `protocol` |
| `logs` | 2 | `state_dir`, `server_log`, `client_logs[]`. Rows: `path`, `exists`, `size_bytes`, `modified_unix`; client rows add `pid`. |
| `ls` | 4 | `sessions[]`, `terminals[]`, `unreachable[]`, `resources[]`, `hosts[]`, `hosts_complete`. A partial listing can exit 0. [Fields and scope](./building.md#session-inventory). |
| `ls --all` | 1 | `hosts[]` (`name`, `label`, `kind`, `reachable`, `sessions[]`, optional `endpoint` and `error`). [Host probes](./building.md#session-inventory). |
| `search` | none | `hits[]` (`pane`, `session`, `lines_up`, `nth`, `text`). Empty results exit 1; `nth` counts matches in that pane from zero, newest first. |
| `wait` | by target | On a pane, stdout holds the screen on match or timeout. For a tree or text document, stdout holds the matching snapshot only on success. A timeout: `timed_out` on stderr, exit 124. |
| `resource show` | 1 | `resource`, `kind`, `parent`, `session`, `title`, `cwd`, `lifecycle`, `exit`, `producer`, `control`, `input_holder`, `viewers`, `process`, `tags`, `notify`, `agent`, `program_status`, `controller`, `sized_by`, `ports`, `agent_session` (`provider`, `native_id`, `state`), `unreachable` |
| `resource methods` | 1 | `resource`, `kind`, `methods[]` (`name`, `facet`, `verb`, `mutating`, `dangerous`, `available`, `reason`) |
| `resource wait` | 1 | `resource`, `outcome` (`exited`: 0, `gone`: 1, `timed_out`: 124), `exit` (nullable; `status`, `signal`, `reason`, `exited_at_ms`), `retained`, `waited_ms`, `cursor`, `evidence_lost`. A gap can hide a process exit. |
| `resource show` with a full `^KEY` | 2 | `authority`, `resource`, `session`, `kind`, `name`, `terminal_id`, `execution`, `execution_ref`. Read the current activation; use the original execution reference to check an earlier one. |

## Durable terminals and executions

These commands and [fleet](./fleet-assignments.md#fleet-json-results) always
return JSON. [Creation and retry](./scripting.md#durable-terminal-creation).

| Command | Result |
| --- | --- |
| `api describe` | `schema_version`, `source`, `authority`, `instance`, `authorization`, `operation`. |
| `api call` | The selected operation's result. Check `api describe` on the same server before constructing the request. |
| `terminal create`, `terminal operation` | Version 1 receipt: `idempotency_key`, `authority`, `session`, `resource`, `placement` (`arrangement`, `entry`), nullable `execution`, `execution_ref`, `terminal_id`, and `replayed`. |
| `resource list` | Array of the version 2 resource records described above. |
| `resource execution` | Version 1: `execution`, `status` (`observed`, `timed_out`, `superseded`, `unavailable`), nullable `observation`. `timed_out` exits 124. |
| `terminal run` | Version 1: `authority`, `session`, `idempotency_key`, `status`, nullable `receipt` and `result`. A launch error adds `error`; a failed execution query adds `observation_error`. |

The receipt's `execution_ref` identifies one attempt by `authority`,
`resource`, `activation` and `instance`. Its `execution` and the result's
`observation` describe `activation`, `instance`, `state`, `outcome`,
`diagnostic` and `persistence_pending`.

For `terminal run`, check `status` before interpreting the exit code:

| `status` | Exit |
| --- | --- |
| `exited`, `signaled` | Child code or 128 plus signal, respectively. Values outside 0–255 become 1. |
| `timed_out` | 125. Waiting stopped; the process may still be running. |
| `launch_failed` | 126. Launch failed before the requested program ran. |
| `launch_not_sent`, `launch_refused` | 2 for an invalid request, otherwise 1. |
| `launch_unknown`, `execution_unknown` | 1. Reconcile the original receipt before retrying. |

An invocation error before the run report writes `schema_version: 1`
and `error` (`code`, `message`, `outcome: "not_sent"`) to stderr.

## Agent streams and receipts

Before `agent answer` checks the question, target resolution can fail:

- Exit 1: `invalid_selector`, `no_such_target` or `partial_view`
  (partial fleet or agent index; the pane may still exist).
- Exit 2: `ambiguous_target`, `selector_not_single`, `agent_withdrawn`
  or `wrong_resource_kind`. Check the terminal ID before retrying.

See [agent results](./json-results.md#agent-and-mail-results) for base
fields. These modes change what to expect:

| Command | Additional behavior |
| --- | --- |
| `agent wait --any` | `observations` counts `agents`, `edges`, `pushes`, `polls`. On timeout `terminal`, `baseline`, `state`, `edge`, `agent` and `detection` are null. |
| `agent prompt --wait` | A delivered prompt can exit 124 with its receipt. `matched_by` is `transition` or null; without a wait, `waited_ms` is null. |
| `agent log --follow` | Each line is a record (`seq`, `ts_ms`, `type`, `data`), not the enclosing document. |
| `agent tree click --wait-until` | Read the click receipt first. A match produces a second JSON document with the tree. |
| `agent tree mirror` | Initial `schema_version: 1`, `resource`, `pid`, `app`. |
| `agent surface mirror` | Initial `schema_version: 1`, `resource`, `target`. |
| `agent page mirror` | Initial `schema_version: 1`, `tree`, `surface`, `title`, `url`. |

## Snapshot cells

`--cells` lists styled or marked cells in row order. Each has zero-based
`col`, `row`, `style` and optional `semantic` (`prompt` or `input`; never
`output`). Wide glyph tails are skipped. `--rendered` includes every cell:
`grapheme` is `" "` for a blank and `""` for the second half of a wide glyph.

Both styles carry booleans `bold`, `faint`, `italic`, `underline`, `blink`,
`inverse`, `invisible`, `strikethrough`, `overline`. Each of `fg` and `bg`
has `kind`: `default`, `palette` with `index`, or `rgb` with `r`, `g`, `b`.
All color components and indices range from 0 to 255.

For HTML or VT, read `rendered`; `lines` and `scrollback` are empty.
A reply missing `rendered` exits 2 (`format_unsupported`). `--since-agent`
can exit 2 with `server_too_old` or `no_agent_record`.

## Resources and layout

The remaining tables omit `schema_version` where present. A command report
contains `command`, `ok` and `lines[]`. Keep enrollment, pairing, ticket
and grant results out of logs.

| Command | Fields |
| --- | --- |
| `share`, `workload` | Parent option inherited by the selected subcommand. Both parents require a subcommand. |
| `api list` | `source`, `authority`, `instance`, `authorization`, `operations[]`, `error_outcomes`, `execution_contracts`, `events`. Connection failure exits 1: text on stderr, or `error.code: "transport"` JSON under `--json`. |
| `snapshot` | Pane v3: `pane`, `cols`, `rows`, `cursor`, `lines`, `scrollback`; optional `title`, `cells`, `soft_wrap`, `truncated`, `truncated_reason`, `rendered`, `rendered_error`. Rendered view v1: `cols`, `rows`, `cursor`, dense `cells[]`. See [snapshot JSON](./scripting.md#snapshot-json) for resource variants. |
| `watch` | One [watch event](./resource-kinds.md#watch-events) per line. Optional final stderr resume record: `cursor`, `cursor_void`. |
| `whoami` | Raw server record: `principal`, `credential_id`, `auth_route`, `peer_uid`, `serving_user`, `host`, `server_version`, `ssh_client`. |
| `cp` | `src`, `dst_host`, `dst_path`, `bytes`, `sha256`. |
| `notify`, `notify-mode`, `seen` | Respectively `terminal` and `note`; `terminals` and `mode`; `terminals`. |
| `open-url`, `pane link`, `reopen` | Respectively `url`, `opened`; `id`, `link`; `terminal_id` (string). |
| `tag add`, `tag rm`, `tag ls` | `terminals[]` (`terminal`, `tags`). |
| `insert-pane`, `swap-pane` | `operation`, `session_id`. Insert adds `target_terminal_id`, `new_terminal_id`, `direction`, `ratio`. Swap adds `first_terminal_id`, `second_terminal_id`. |
| `slot add`, `slot out`, `slot next`, `slot prev` | `operation`, `session_id`, `terminal_id`. Add includes `slot_terminal_id`. Out includes `direction`, `ratio`. |
| `mv` | Pane placement: `operation`, `session_id`, `source_terminal_id`, `target_terminal_id`, `direction`, `ratio`; cross-session adds `source_session_id`, `cross_session`. Session destination uses the organization receipt below. |
| `rm`, `lock`, `unlock`, `project link`, `project unlink`, `relaunch` | Organization commit: `verb`, `target`, `key`, `revision`, `terminal_id`. Link and unlink add `session` and nullable `project`. Raw relaunch may instead report `verb`, `operation`, `admission`, `execution`. |
| `restore` | `restored[]`. Dry run (`dry_run: true`): `key`, `action`. Applied: `key`, `result`, plus `terminal_id` on relaunch or `code`, `message`, `review` on refusal. |
| [`archive import`](./compatibility.md#session-archive-json) | `--plan --json` wraps lines. Otherwise, with or without `--json`: v2 `restored[]`, `skipped_existing[]`, optional `warnings[]` (`session`, `message`), `failed[]` (`name`, `reason`, exit 1). |
| `organize` | `judge`, `judge_error`, `dry_run`, `panes_considered`, `plan`, `applied`, `failures`, `skipped`. Undo: `undone`, `failures`, `skipped`. |

## Projects and repositories

| Command | Fields |
| --- | --- |
| `project init`, `project trust`, `project untrust` | Command report. |
| `project list`, `project status` | `projects[]` (`name`, `path`, `root`, `recipe`, `session`, `open`). Status: `path`, `recipe`, `present`, `explicit`, `trusted`, `sha256` (null if absent). |
| `project open` | `project`, `path`, `session`, `created`, `terminal_id`. |
| `project inspect` | `repo` (`path`, `head`, `branch`, `detached`); `worktrees[]` rows add `current`. |
| `worktree list`, `worktree new`, `worktree open`, `worktree remove` | `path`, `session`, nullable `branch`. `worktrees[]` adds `detached`, `current`, nullable `head`, `bound` (null offline). New/open add numeric `terminal_id`; remove adds `killed_session`, `removed: true`. |
| `git status`, `git branches`, `git diff`, `git log`, `git show`, `git pr` | `terminal_id` and `answer`. See [Git results](./mcp-tools.md#git-results) for every `kind` and nested field. A `refused` answer goes to stdout with exit 1. |

## Recordings and setup

| Command | Fields |
| --- | --- |
| `rec`, `rec mark`, `play` | Record: `path`, `format`, `bytes`, `duration_ms`, `frames`, `cols`, `rows`, `truncated`. Mark: `label`, `recordings`. Play: `terminal_id`, `path`, `cols`, `rows`, `events`, `speed`, `idle_limit`, `duration_ms`, `passes`. |
| `theme list`, `theme show`, `theme install` | List: `active`, `file`, `themes`. Show: `theme` (`name`, `path`, `source`, `mode`, `colors`, `ansi16`, `contrast`). Install: `installed` and `mode` for one entry; `installed[]` for a collection. |
| `theme set`, `theme remove`, `omarchy setup`, `omarchy remove` | Command report. |
| `omarchy status` | `checks` maps check names to booleans. |
| `terminfo status`, `terminfo setup`, `terminfo host` | Status: `term`, `configured`, `reason`, `entry`. Setup: `entry`, `ssh_guard`, `term`. Host: `host`, `installed`. |
| `skill setup`, `skill status`, `skill remove` | `schema: "phux.skill-setup/v1"`, `action`, `dry_run`, `scope`, `agents[]` (`agent`, `detected`, `skill`, `hook`). |
| `migrate` | `sources`, `agent`, `config_path`, `theme`, `launched`, `prompt_bytes`, `prefix`, `mode`. Print mode may include `prompt`. |

## Diagnostics and services

| Command | Fields |
| --- | --- |
| `audit tail`, `audit verify` | [Audit records and verification failures](./compatibility.md#audit-results). |
| `report`, `report new`, `report show` | List: `reports_dir`, `latest`, `reports[]`. New/show: `id`, `path`, `report`. |
| `doctor` | [Local checks and host checklist](./compatibility.md#diagnostic-results). |
| `perf`, `perf alloc`, `perf trace` | [Performance samples, allocation and trace results](./compatibility.md#performance-results). |
| `service install`, `service prune-logs`, `service reconcile`, `service uninstall` | Command report. |
| `server restart` | Command report by default. With `restore.on-start = false`, a successful restart runs `restore` and returns its result. |
| `service status` | `supported`, `installed`, `unit` (null if unsupported), `state` (`not_installed`, `armed`, `running`, `stopped`), `running`, `armed`. All four states exit 0. |
| `server permissions` | [Privacy report and settings result](./compatibility.md#server-permissions). |
| `upgrade` | [Result](./compatibility.md#upgrade-result). |
| `update`, `channel` | [Update result v2](./compatibility.md#update-result). |
| `policy` | `path`, `store`, `reason`, `fix`, `profile`, `managed_by`, `min_version`, `websocket_origins`, `audit_reads`, `version`, `features`, `warnings`. Optional `explain`: `sources`, `direction`, `host`, `peer`, `decisions`. |

## Hosts and access

| Command | Fields |
| --- | --- |
| `forward ls`, `forward close` | List: `operation`, `listeners[]` (`id`, `direction`, `client_id`, `client_name`, `listen_host`, `listen_port`, `host`, `port`, `since_ms`, `active`, `to_target`, `from_target`). Close: `closed`. |
| `host ls`, `host show` | List: `hosts[]` (each adds nullable `theme`), `local` (`name`, `color`, `theme`, `cert_fingerprint`). Show: `host`. Rows include `name`, `role`, `endpoint`, `enabled`, `token_file`, `cert_fingerprint`, `tls_server_name`, `session`, `ssh`, `direct`, `client_cert`, `client_key`, `client_key_kind`, `color`. |
| `host add`, `host renew` | `host`, `enrollment` (`status`, `error`, `credential_id`, `expires_at`, `previous_credential_id`, `previous_revoked`, `warnings`); add may include `hub_service` and `hub_reload`. |
| `host disable`, `host enable`, `host rename`, `host rm` | Disable/enable: `host`, `requires_restart`, optional `hub_reload`. Rename: `renamed` (`from`, `to`, `role`), `requires_restart`, optional `hub_reload`. Remove: `removed` (`name`, `role`), optional `revoked_credentials`, `hub_reload`. |
| `host color`, `host discover`, `host upgrade` | Color: `host` (`name`, `local`, `color`). Discover: `tailscale` (`state`, `cli`, `auth_url`, `tailnet`, `self`), `peers[]`. Upgrade: `hosts[]` (`name`, `status`, `previous_endpoint`, `endpoint`, `candidate`, `error`). |
| `host ticket`, `host join` | Ticket: `satellite`, `ticket_id`, `expires_at`, `hub`, `ca_fingerprint`, `join_code`, `enabled`, `link`, `hub_reload`. Join: `satellite`, `hub`, `credential_id`, `client_cert`, `client_key`, `link`, `server_reload`. |
| `relay pair`, `relay connect` | Pair: `route`, `token`, `cert_fingerprint`, `tokens_path`. Connect: `relay`, `token_file`, `cert_fingerprint`, `config_path`, `policy_set`, `tunnel` (`state`, `error`). |
| `pair` | `token`, `cert_fingerprint`, `overlay_addresses`, `ws_addr`, `quic_addr`, `connect_link`, `tokens_path`, `credential_id`, `generation`, `expires_at`. Additional fields can include `ca_fingerprint`, `single_use`, `link_expires_at`, `enrollment_ticket`, `enrollment_ticket_id`, `enrollment_expires_at`, `relay`. |
| `pair ls`, `pair prune`, `pair revoke`, `pair rotate` | `operation`, `tokens_path`. List adds `tailnet_owner`, `credentials`. Prune: `unused_for`, `revoked`. Revoke: `credential_id`. Rotate: `credential_id`, `generation`, `token`, `overlap_seconds`. |
| `workload authority`, `workload list` | Authority: `ca_fingerprint`, `created`; rotation: `rotated`, `ca_fingerprint`, `previous_ca_fingerprint`, `server_cert_fingerprint`, `retired_suffix`. List: `registry_instance`, `registry_generation`, `credentials`. |
| `workload add-key` | `operation`, `credential_id`, `material`, `scopes`, `principal`, `expires_at`, `registry_generation`, `certificate_written`, `replaced`, conditional `certificate_chain`. |
| `workload grant`, `workload ungrant`, `workload repair-paired` | `credential_id`, `registry_generation`, `updated`, `scopes`. Grant/ungrant add `operation`, `scope`, `meaning`. |
| `workload revoke`, `workload sync-managed` | Revoke: `operation`, `credential_id`, `revoked_at`, `newly_revoked`, `registry_generation`; ticket variant uses `ticket_id`, `newly_revoked`, `operation`. Sync: `operation`, `org`, `added`, `updated`, `removed`, `unchanged`, `registry_generation`, `restart_required`. |
