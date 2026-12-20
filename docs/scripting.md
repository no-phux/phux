---
group: automate
order: 1
---

# Shell scripting

Every `phux` command except `phux` and `phux attach` runs without a UI, so a
script can create panes, type into them, read their screens, and wait for
output while a person watches, or nobody does.

[Using phux as an agent](./agent-quickstart.md) is the shortest install-and-drive
path. Every flag is in the [CLI reference](./reference/cli.md).

## Targets

A target names a session, tab, or pane: `work`, `work:1.0`, `@7`, `'#build'`
([grammar](./concepts.md#targets), `phux help targets`). **Use `@N` in
scripts.** Names and tags can change under you, and `.` is whatever a person
is looking at. Inside a pane, `$PHUX_TERMINAL_ID` is its number and
`$PHUX_SOCKET` its server.

## Creating panes and sessions

`phux new --json -s NAME` creates a session without attaching. Use
`phux spawn --session NAME` to add a tab to a specific existing session,
including an empty one. Without a placement flag, spawn uses the parent
pane's session when known, or the most recently active session. Both
commands print the new pane's `terminal_id` with `--json`. This creates
a shell pane and drives only it:

```sh
(
  set -eu
  session="phux-demo-$$"
  created=$(phux new --json -s "$session" -- sh)
  pane="@$(printf '%s\n' "$created" | jq -er .terminal_id)"
  phux run --timeout 10 "$pane" 'printf "hello from phux\n"'
  phux snapshot "$pane"
  printf 'The shell is still running. From a terminal: phux attach %s\n' "$session"
)
```

```sh
phux spawn --target @7 --split horizontal --ratio 0.6 -c ~/src/api -- htop
phux spawn --session work -- htop
phux spawn --retain=600 -- make test
```

- `phux new` starts a server if none is running; `phux spawn` does not and
  exits 1 with `no_server`.
- `phux new --json` fails if the session exists. Pick a fresh name, or
  `phux kill --yes NAME` first. A command that cannot start exits 1 with
  `spawn_failed` and leaves the session holding the failed launch.
- `--split horizontal` stacks (new pane below), `vertical` places side by
  side; both need `--target`.
- `--retain=DURATION` keeps an exited pane readable by `phux resource show` and
  `phux resource wait`. Write it with `=` so a following command is not read
  as the number. It applies to unplaced spawns.
- If a placed spawn's reply is lost, read its receipt with
  `phux terminal operation` using the session and key from the error, rather
  than spawning again.

### Picking, moving files and recovering a pane

| Example | Contract |
| --- | --- |
| `phux pick test deploy` | Writes the choice to stdout. Exit 1 on cancellation, 2 without a terminal. |
| `phux upload --json @7 ./report.txt` | Transfers a local file to the pane's machine without pasting. Check the receipt even on nonzero exit; an unknown outcome needs reconciliation. |
| `phux download edge:/srv/report.txt ./report.txt` | Copies from a linked machine. Verifies SHA-256 before moving the file into place. Refuses to overwrite by default. |
| `phux take --ttl 30 @7` | Acquires exclusive input for this connection only. It ends when the command exits, even before the TTL. Use `phux attach --take` to keep control. |
| `phux give @7` | Releases only this connection's lease. To release another attached client's lease, use that client's `give-input` key or detach it. |
| `phux detach work` | Detaches every client of `work`. Omitting the session targets **every attached client**. |
| `phux reopen` | Restores the last close still eligible for Undo Close. Exits 1 when none remains. |

## Typing into a pane

Flags go before the target; every argument after it is a key. A named key
(`Enter`, `Tab`, `Escape`, `Up`, `C-c`, `M-x`) is pressed; anything else is
literal text.

```sh
phux send-keys @7 'make test' Enter
git diff | phux paste @7     # one paste, multi-line intact; does not submit
phux send-keys @7 Enter
```

## Running a command

`phux run` types a command into a pane's shell, waits, prints its output, and
exits with the command's status:

```sh
if phux run --timeout 300 @7 'cargo test'; then echo "tests passed"; fi
```

**`run` only types into sh, bash, zsh or fish.** With anything else in the
foreground it exits 2, because the bytes would be keystrokes (`--force`
skips the check). `--timeout` (default 600) covers the whole run; a timeout
exits 125 and neither stops the command nor takes back what was typed.

## Reading a screen

An ordinary `phux snapshot` reads a pane without attaching, resizing or
moving focus. `--rendered` attaches a headless client to compose a frame.

```sh
phux snapshot @7                         # text
phux snapshot --to-cursor --tail 5 @7    # the last 5 rows, ending at the prompt
phux snapshot --json --tail 200 --unwrap @7
phux snapshot --format html @7           # with colors
phux snapshot --out frame.png @13        # a pixel surface or document
```

Piped, the text is the rows alone, without the frame a terminal gets.
`--scrollback` takes a count only as `--scrollback=N`.

On a document resource, `snapshot` prints its content by kind; a pixel
surface needs `--out FILE`. Printed document text has control characters
replaced by visible signs so it cannot drive your terminal. Use `--out`
for exact bytes. `--json` reports the result by resource kind.

### Snapshot JSON

| [Invocation](./reference/cli.md#phux-snapshot) | Result alongside `schema_version` |
| --- | --- |
| Pane, v3 | Numeric `pane`, `cols`, `rows`; nullable `cursor` (`x`, `y`, `visible`); string arrays `lines` and `scrollback`, oldest first. |
| Pane with `--cells` | Adds sparse `cells` with `col`, `row`, optional `semantic` and `style`. |
| Pane with `--format html` or `--format vt` | `rendered` holds `format` and `data` (HTML text or base64 VT bytes). |
| `--rendered`, v1 | `cols`, `rows`, nullable `cursor`, dense row-major `cells` of `grapheme` and `style`. Index with `y * cols + x`. |
| Tree | `seq`, `document` (null before first publication). |
| Typed document | `seq`, `bytes` (count), `content_type`, `format`, `width`, `height`, `text`. Unavailable details are null. |
| Document, tree or pixel surface with `--out FILE` | `seq`, `bytes`, `content_type`, `format`, `width`, `height`, `out` (path). |

A pane can also carry `title` and `soft_wrap` (row indices for `lines`
and `scrollback`). Missing wrap information differs from empty lists.
`truncated: true` with `truncated_reason: "row_window"` means the requested
row range dropped earlier rows. It tells you nothing about history already
evicted by the terminal.

To find which pane printed something, `phux search TEXT` reads every pane
you may observe, newest match first, and exits 1 when none has it. In the
terminal client, *Find in all panes…* in the command palette lists the same
hits; choosing one opens copy mode on it, first opening a linked machine's
pane here in a tab.

## Waiting for output

`phux wait` polls a pane's screen. It exits 0 on a match and 124 on timeout.
Add `--json` to print the last screen in either case.

```sh
phux wait --until 'Finished' --timeout 300 @7
phux wait --regex 'test result: (ok|FAILED)' --output-only --timeout 300 @7
phux wait --json --idle 750ms --timeout 30 @7
```

`--until` also matches the command you just typed. `--output-only` skips
lines the shell marked as input, which needs OSC 133 shell integration.
`--idle MS` waits for the screen to hold still and is the default without a
pattern. On an accessibility tree or text document, `wait` follows the
resource instead. Terminal-only verbs refuse other resource kinds with
`wrong_resource_kind` (exit 2) before sending anything.

## Watching events

`phux watch` streams a pane's events, one per line, or JSON lines with
`--json`; `phux watch --all` streams every pane's and session's events at
once. `--until EVENT` exits 0 at the first match; the event names are in
the [CLI reference](./reference/cli.md#phux-watch). Server-wide events such
as `session_created` never reach one pane's stream, so they need `--all`.

```sh
phux watch --until command_finished --timeout 600 @7
phux watch --until asked --timeout 600 @7    # the agent asked a question
phux watch --all --until session_created --timeout 600
phux resource wait --timeout 60 @7           # until the process exits
```

A timeout exits 124. If the stream ends before the requested event, `watch`
exits 1. Without `--until`, a pane closing normally exits 0. If stderr ends
with a [resume cursor](./building.md#follow-events), pass it to `--after`.

`resource wait` exits 0 when the process exits, 1 when the pane is gone,
and 124 on timeout.

## Running a command when an event happens

`phux on` runs a local argv for each matching live journal event, with that
event's `phux watch --json` line on stdin:

```sh
phux on command_finished --target @7 -- jq -r '"\(.terminal) exited \(.exit_code)"'
```

No shell expansion. Handlers run one at a time, with only `PATH` inherited
and a 30-second limit. It is a live subscription, not a queue: no history,
no `--after`, no reconnect; a gap, disconnect, or handler failure exits
nonzero. It follows one pane, so server-wide events such as
`session_created` are refused (exit 2). Run only handlers you trust and treat event fields as data. For
server-side rules, use [hooks](./hooks.md).

## Organizing panes

```sh
phux tag add @7 build    # target it as '#build' (quote it: # starts a shell comment)
phux ls --json
phux kill --yes @7       # end a pane
phux rm --yes @7         # forget a pane whose process ended
```

`phux ls work --json` limits the inventory to the `work` session and
includes its `panes` array. `phux ls -l --json` includes that array for
every local session.

`phux ls --json --process` adds each terminal's `process`, the object
`phux resource show --json` reports: the foreground process group's
`pgid`, `start_ms` and `name`, so one call matches every pane to the
process table. An exited pane's `process` has `exit` set and a `null`
`foreground`; `process: null` means the server could not read it. It reads
each pane's state, so it costs one request per pane.

```sh
phux ls --json --process | jq -r '.resources[] | select(.process.foreground) | "\(.id) \(.process.foreground.pgid) \(.process.foreground.start_ms)"'
```

### Child panes

A pane spawned from inside another pane is its child: `phux spawn` records
the pane it runs in (`$PHUX_TERMINAL_ID`) as the new pane's parent, and so
does the MCP `phux_spawn` tool. `--parent @N` names another, `--parent none`
none. A named-session spawn only records a parent if you pass `--parent`.
`phux ls --json` lists it as the terminal's `parent`, and Rune's
sidebar folds children under their parent with a count. The parent is stored
as `phux.parent/v1` pane metadata; closing the parent closes nothing, and
its children keep naming it.

### Unseen marks

The server marks a pane when something happens in it that nobody saw: it
printed (`output`), rang its bell (`bell`), or its agent went from working or
blocked to done (`finished`). `phux ls --json` lists the strongest as the
terminal's `unseen`, and omits it once someone has looked:

```sh
phux ls --json | jq -r '.resources[] | select(.unseen == "finished") | .id'
phux seen @7             # or a session, group or #tag
```

A look clears the mark on every client. Rune and the terminal UI report the
panes in front of you, and a pane in some client's view collects no mark.
The terminal UI draws the mark on its sidebar's tab and agent rows, and
<kbd>C-a</kbd> <kbd>v</kbd> (`next-unseen`) visits the panes waiting on you,
then those that finished or rang, then those that printed, oldest first within
each. Marks survive `phux upgrade`, not a server restart. They are the
`phux.unseen/v1` pane metadata; a program that shows panes reports with
`phux.in-view/v1` (`true` or `false`) after attaching.

**Destructive verbs ask.** `kill`, `rm`, `detach`, `approve` and
`signal interrupt|terminate|kill` ask on a terminal; without one they exit 2
(`confirmation_required`) unless you pass `--yes`. Every state-changing verb
takes `--json`.

## Notes

`phux notify` tells the person something without writing into a pane:

```sh
phux notify --level warn "deploy 90%" "us-east still rolling"
```

Rune and the terminal UI show it as a toast; an out-of-sight `warn` or
`error` also raises a notification, per `[notifications]` in
[config](./reference/config.md). Each note replaces the pane's last one and
is stored as `phux.note/v1` pane metadata. A pane's OSC 9 and 777 become
its note too, marked `"notify": true` so it notifies out of sight like a
`warn` note, unless `[notifications] from-programs = "off"`
([program protocol](./program-protocol.md#relationship-to-other-sequences)).

## The clipboard

Inside a pane, `phux clipboard copy` puts standard input on the clipboard of
the person typing there, on their machine, and `phux clipboard paste` prints
it, even when the pane runs on another host. The attached client treats them
as the pane's own OSC 52 write and read, so `defaults.clipboard-write` and
`defaults.clipboard-read` apply, with the same prompt
([clipboard](./program-sequences.md#clipboard-osc-52)). A paste exits 1 when
the read is denied or declined. Shims make `pbcopy` and `pbpaste` use them:

```sh
printf '#!/bin/sh\nexec phux clipboard copy\n' > ~/bin/pbcopy
printf '#!/bin/sh\nexec phux clipboard paste\n' > ~/bin/pbpaste
chmod +x ~/bin/pbcopy ~/bin/pbpaste
```

## JSON output and errors

Use the [command reference](./reference/cli.md) for accepted flags and
`phux --capabilities --json` for the installed command and version lists:

```sh
phux --capabilities --json | jq -r '.json_contracts[] |
  [.invocation, .kind, (.schema_version // "—")] | @tsv'
```

Read `document` as one JSON value. For `ndjson` (`watch`, `agent log
--follow`), decode one record per line. Check versions by invocation:
even two forms of [snapshot](#snapshot-json) have different layouts.
Ignore unfamiliar fields within a version. A CLI refusal normally leaves
stdout empty and writes one error object on stderr:

```json
{"error":{"code":"no_such_target","message":"no such target: @99"},"exit_code":1,"remedy":"run `phux ls` to see live sessions and panes","schema_version":1}
```

For this envelope, branch on `error.code`, never `message`. See
`error_codes` in `phux --capabilities --json` for the code list.
`cli_error` is a failure with no more specific code yet; its `exit_code`
is still the process's status. Warnings printed on the way to a failure
are in the document's `warnings` array, not on a line of their own.

Keep stdout and stderr separate. Some commands return data on failure:

- When `phux agent wait --json` times out (124), stdout reports
  `satisfied: false` and `edge: null`; stderr reports `timed_out`.
- `phux share changes --json NAME` returns an unversioned object on
  stdout. For `op: "changes"`, pass `cursor` to `--after` even if
  `changes[]` is empty. For `op: "cursor_expired"` (exit 1), list the
  share again and resume from `oldest`. For `op: "error"` (exit 1),
  read the top-level `code` and optional `detail`, `current_rev` and
  `current_sha`.

Setup verbs whose answer is a few sentences (`service install`,
`config init`, `theme set`, `project trust`) print one document on
success:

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

### Agent and mail results

These v1 success documents include `schema_version`. For input commands,
save `operation_id` before interpreting the receipt. A state change and
delivery are separate observations.

| Command with `--json` | Fields to read |
| --- | --- |
| [agent list](./reference/cli.md#phux-agent-list), live `show`, live `explain` | `agents[]` even for a single target. Reports include `terminal`, `session`, `window`, `agent` (`id`, `label`, `kind`), `state`, `confidence`, `attention`, `title`, `cwd`, `sources`, `explanation`, `agent_session`, `address` and `address_refusal`. |
| `agent explain --file` | Offline `capture` metadata and `explain` evidence. |
| `agent set`, `agent clear` | `action`, `terminal`, `record`. |
| `agent fork` | `terminal_id`, `parent`, `placement`, `integration`, `plugin`, `argv`. |
| `agent session open` | `resource`, `parent`, `provider`, `native_id`. |
| `agent emit` | `resource`, `seq`, `ts_ms`, `type`. |
| `agent log` without `--follow` | `resource`, `parent`, `provider`, `native_id`, `records[]`. |
| [agent start](./reference/cli.md#phux-agent-start) | `terminal`, `name`, `kind`, `integration`, `started`, `ready`, `readiness` (nullable). A ready result includes `state` and `shell_check`. |
| [agent wait](./reference/cli.md#phux-agent-wait) | `satisfied`, `terminal`, `baseline`, `state`, `edge` (`from`, `to`, `via`), `agent`, `observations`, `detection`. |
| [agent prompt](./reference/cli.md#phux-agent-prompt) | `terminal`, `delivery`, `operation_id`, `agent`, `pre_submit_state`, `submit_ms`, `attempts`, `transition_observed`, `matched_by`, `edge`, `waited_ms`, `degraded_to_polling`, `staleness_bound_ms`. |
| [agent send-keys](./reference/cli.md#phux-agent-send-keys) | `terminal`, `agent`, `keys`, `verified`, `delivery`, `operation_id`, `attempts`. |
| [agent answer](./reference/cli.md#phux-agent-answer) | `terminal`, `ask` (`id`, `question`, `suggestions`), `answer`, `source`, `operation_id`, `delivered`. |
| [mail send](./reference/cli.md#phux-mail-send) | `mail` object, `operation_id`, `scope`, `replayed`. |
| `mail read`, `mail wait` | `reader`, `mail[]`. Wait adds `text` and, for a nonempty leased batch, `receipt`. |
| `mail ack` | One `mail` object. |
| `mail release`, `mail settle` | `reader` and respectively `released` or `settled`. |

Mail above also carries `schema: "phux.coord/v1"`. Messages contain
`id`, `thread`, `from`, `to` (array), `body`, `created_at`, and read and
acknowledgement timestamps (`read_at`, `acked_at`). `mail hook-context`
instead writes a hook reply. For matching tool inputs and outputs, see
[MCP](./agents.md#mcp).

### Configuration inputs and provenance

Use the [configuration schema](./spec/config.schema.json) for types and
enum choices and the [annotated defaults](./reference/config.md) for a
complete example. Validate a candidate before reloading:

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

## Exit codes

[Exit codes](./reference/exit-codes.md) lists them. `run` exits with the
command's status. `phux agent answer` exiting 3 (`answer_delivery_unknown`)
means part of the answer may have arrived: read the pane, never resend.

## Durable terminal creation

For integrations that must survive lost replies and restarts, the server's
public workflow creates, places and starts a terminal in one committed
intention, addressed by durable keys instead of `@N`. Ask the connected
server for its contracts:

```sh
phux api list
phux api describe terminal.create
```

| Intention | CLI | MCP |
| --- | --- | --- |
| Create, place, start | `phux terminal create --request-json JSON` | `phux_terminal_create` |
| Recover a receipt, no effects | `phux terminal operation` | `phux_terminal_operation` |
| Reconcile a resource | `phux resource show --json ^RESOURCE_KEY` | `phux_resource_show` |
| Read or wait for one execution | `phux resource execution --request-json JSON` | `phux_execution_result` |
| Read current questions | `phux api call question.list` | `phux_agent_questions` |

For the simple case, `phux terminal run` launches argv in a new terminal and
waits for it:

```sh
phux terminal run --session work -- make test
```

It exits with the child's status (128 + signal if signaled), 125 when
`--timeout` expires (the child keeps running), 126 on a confirmed launch
failure, and 1 when the outcome is unknown. The JSON `status` tells these
apart from a child exiting with the same number.

A full request, from the session's durable key in `phux ls --json`:

```sh
session=$(phux ls --json | jq -r '.sessions[] | select(.name == "work") | .key')
key=$(openssl rand -hex 16)
jq -n --arg session "$session" --arg key "$key" \
  '{session: $session, idempotency_key: $key, argv: ["/bin/sleep", "30"]}' |
  phux api call terminal.create --request-json -
```

- Argv runs directly in a **new** process: never shell source, never typed
  into an existing terminal. Empty argv starts the default shell.
- An explicit `cwd` must be absolute and exist on the server; it never falls
  back to another directory.
- Membership, placement and launch intent commit together. A refusal starts
  no process; a failed launch leaves a committed `failed` execution, with
  nothing to roll back.
- **Success means intent committed**, not that the process ran or the task
  finished. Save `resource`, `execution_ref` and the key from the receipt;
  `terminal_id` is a current handle only, never a durable address.
- Pass requests on stdin (`-`) so argv and environment stay out of the
  process list. Supported is not authorized: discovery needs global
  `INVENTORY`, placed creation `CREATE` and `ORGANIZE` on the session, and
  lookup `INVENTORY` there.

### Lost replies and retry scope

After a timeout or unreadable reply the outcome is unknown. Read the receipt
before anything else; the lookup never launches or edits:

```sh
phux terminal operation --session "$session" --idempotency-key "$key"
```

Resending the identical request with the same key replays the original
receipt without effects; the same key with another payload is refused.
Receipts survive reconnects and restarts on the same authority for 24 hours
or until 10,000 newer ones evict them. After that, lookup reports
`receipt_not_retained` (outcome `unknown`), and reusing the key executes
again. There is no exactly-once guarantee beyond retained receipts:
reconcile with `phux resource show --json "^$resource"`, which works after
exit, restart and receipt eviction, and follows the resource's latest
activation.

### Exact execution results

```sh
phux resource execution --request-json "$(jq -c '{execution: .execution_ref, timeout_secs: 30}' receipt.json)"
```

Without `timeout_secs` it reads once; with 1 to 3600 it waits while the
execution is active. `observed` carries the state and outcome (exit, signal,
failed launch, lost). `superseded` means a relaunch replaced it;
`unavailable` means the evidence is gone. Neither means the process never
ran. A timeout exits 124; a settled read exits 0, with the process status in
`observation.outcome`.

**After a restart, `failed` or `completed` with `unobserved` does not prove
no process started.** The launch intent committed; durable evidence of the
process did not. Reconcile external effects before retrying them. While
`execution.persistence_pending` is set, the state shown is the last
committed one, not proof the process is still running.
