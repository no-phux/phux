---
group: automate
order: 6
nav: CLI results
---

# CLI results

JSON fields for sessions, panes, runs, inventory and durable terminals.

Arguments are in the [CLI reference](./reference/cli.md). Agents, mail,
claims, chat, missions, shares, configuration, plugins and Lua are in
[JSON results](./json-results.md). Layout, projects, recordings and setup
are in [Workspace results](./workspace-results.md). Read stdout separately
from [errors on stderr](./scripting.md#json-output-and-errors).

## Sessions, panes and input

These `--json` results include `schema_version: 1`. A nonzero exit can
still return a receipt on stdout.

| Command | Fields |
| --- | --- |
| `server --ensure` | `running: true`, `socket`, `cli_version`, `server_log`, `disposition` (`reused`, `joined`, `supervised_started`, `daemon_started`) |
| `status` | `running: true`, `pid`, `socket`, `since_unix_secs`, `protocol` and `client_protocol` (`major`, `minor`, `patch`), `server_version`, `client_version`, `features`, `clients`, `sessions[]` (`name`, `windows`, `attached_clients`), `satellite_terminals`, `unreachable`, `keep_awake`, `machine_policy`, `hub`, `unit_hub`, `remote_listeners`, `logs` (`server`, `client_dir`), `pane_problem`. A 2.0 server: `remote_listeners` too, `old_server`, a 1.x one that still runs beside it (`socket`, `pid`, `panes`, `sessions`), and `came_along`, what the first start took over from 1.x (`sessions`, `tabs`, `panes`, `left` with `elsewhere` and `others`, `why_nothing`); each null when there is none. No server: `running: false`, `socket`, `error` (`code`, `message`), `remedy` on stdout, exit 1. |
| `new` | `session`, `terminal_id`. With `--empty`, `terminal_id` is null and `empty` and `keep_empty` are true. |
| `spawn` | `terminal_id`, `satellite` (null locally), `replayed`. A fresh app launch adds `documents[]` (`id`, `kind`, `parent`, `name`, `producer`, `control`). |
| `launch --list` | `integrations[]` (`integration`, `plugin`, `display_name`, `kind`, `agent_kind`, `native`, `native_available`, `native_detail`) |
| `launch --print` | `integration`, `plugin`, `cwd`, `working_directory`, `argv`, `native` (null or `backend` and `provider`) |
| `launch` | PTY: `terminal_id`, `integration`, `plugin`, `argv`. Native: `terminal_id`, `agent_session_id`, `activation`, `integration`, `native: true`, `ready: false`. |
| `run` | `command`, `exit_code`, `output`, `duration_ms`, `truncated`. Output combines both streams; truncation means the start marker fell outside the capture. A completed command returns its code (255 outside 0–255). A phux timeout exits 125 with `timed_out` on stderr. Check `error.recovery.next_action` before retrying. |
| `send-keys`, `paste` | `sent: true`, `pane` and `terminal_id` (first), `terminal_ids[]`, `events` per pane; paste adds `untrusted`. Satellite IDs are null. With `--when-quiet`, `server_too_old` exits 2 and `timed_out` exits 124. Earlier panes in a tag can already have received input; reconcile unknown delivery before retrying. |
| `resize` | `terminal_id` (null for a satellite), `requested` and `applied` (each `cols`, `rows`), `held`. A size mismatch prints the receipt with `held: false` and exits 1. |
| `take`, `give` | `terminal_id` (null for a satellite), `held`, `ttl_secs` (null on release) |
| `signal` | `target`, `signal`, `delivered` and `signaled` (both true) |
| `kill` | `target`, `killed` (nullable count), `members?`, `accepted: true`, `end_observed: false`. Acceptance alone cannot establish process exit. |
| `rename` | `session` (new name), `renamed_from`, `renamed` (`from`, `to`) |
| `detach` | `session`, `detached` (count) |
| `ask` | `event: "asked"`, `terminal`, `id`, `question`, `suggestions[]`, nullable `elapsed_seconds`, `surface?`. [Limits](./building.md#read-and-answer-asks). |
| `approvals`; `approve`, `deny` | [Records](./agent-reference.md#approval-records) and decisions. |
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
| `wait` | by target | On a pane, stdout holds the screen, `outcome` and `polls` on match or timeout. For a tree or text document, stdout holds the matching snapshot only on success. A timeout: `timed_out` on stderr, exit 124. |
| `resource show` | 1 | `resource`, `kind`, `parent`, `session`, `title`, `cwd`, `lifecycle`, `exit`, `producer`, `control`, `input_holder`, `viewers`, `process`, `tags`, `notify`, `agent`, `program_status`, `controller`, `sized_by`, `ports`, `notes`, `agent_session` (`provider`, `native_id`, `state`), `unreachable` |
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

See [Workspace results](./workspace-results.md#resources-and-layout) for
snapshots, watch, tags, pane placement and organization commits.

## Projects and repositories

See [Workspace results](./workspace-results.md#projects-and-repositories)
for projects, worktrees and git.

## Recordings and setup

See [Workspace results](./workspace-results.md#recordings-and-setup) for
recordings, themes, terminfo and skills.

## Diagnostics and services

See [Host results](./host-results.md#diagnostics-and-services) for checks,
reports, service status, updates and policy.

## Hosts and access

See [Host results](./host-results.md#hosts-and-access) for forwarding,
hosts, relays, pairing and workload credentials.
