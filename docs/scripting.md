---
group: automate
order: 1
---

# Shell scripting

A script can create panes, send input, read screens and wait for output without attaching a client.

[Using phux as an agent](./agent-quickstart.md) is the shortest install-and-drive
path. Every flag is in the [CLI reference](./reference/cli.md).

## Targets

A target names a session, tab, or pane: `work`, `work:logs`, `@7`, `'#build'`
([all forms](./targets.md), `phux help targets`). **Use `@N` in
scripts.** Names and tags can change under you, and `.` is whatever a person
is looking at. Inside a pane, `$PHUX_TERMINAL_ID` is its number and
`$PHUX_SOCKET` its server.

## Creating panes and sessions

`phux new --json -s NAME` creates a session without attaching. Use
`phux spawn --session NAME` to add a tab to a specific existing session,
including an empty one. Without a placement flag, spawn uses the parent
pane's session when known, or the most recently active session. Both commands
print the new pane's `terminal_id` with `--json`. This creates a shell pane
and drives only it:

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
  as the number. A placed spawn (`--target`, `--session`) also stays in its
  layout, exited, with its last screen, until closed or the time passes, as
  every placed pane does under `[defaults] retain-on-exit = true`. A server
  too old to do this refuses the spawn with `unsupported_server`.
- If the reply is lost, spawn again with the same `--idempotency-key`: it opens
  [only one](./durable-terminals.md).

### Picking, moving files and recovering a pane

| Example | Contract |
| --- | --- |
| `phux pick test deploy` | Writes the choice to stdout. Exit 1 on cancellation, 2 without a terminal. |
| `phux upload --json @7 ./report.txt` | Transfers a local file to the pane's machine without pasting. Check the receipt even on nonzero exit; an unknown outcome needs reconciliation. |
| `phux download edge:/srv/report.txt ./report.txt` | Copies from a linked machine. Verifies SHA-256 before moving the file into place. Refuses to overwrite by default. |
| `phux take --ttl 30 @7` | Holds exclusive input for your principal (on the owner socket, every local client) until the TTL or `give`. |
| `phux give @7` | Releases your lease. Exits 2 while someone else holds it: use their `give-input` key or detach them. |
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
moving focus. `--rendered` puts a whole session of a 2.0 server in one picture.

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
row range dropped earlier rows; it says nothing about history already evicted
by the terminal.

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
once. `--until EVENT` exits 0 at the first match; event names are in the
[CLI reference](./reference/cli.md#phux-watch). Server-wide events such as
`session_created` never reach one pane's stream, so they need `--all`.

```sh
phux watch --until command_finished --timeout 600 @7
phux watch --until asked --timeout 600 @7    # the agent asked a question
phux watch --all --until session_created --timeout 600
phux resource wait --timeout 60 @7           # until the process exits
```

A timeout exits 124. If the stream ends before the requested event, `watch`
exits 1. Without `--until`, a pane closing normally exits 0.

`resource wait` exits 0 when the process exits, 1 when the pane is gone, and
124 on timeout.

## Running a command when an event happens

`phux on` runs a local argv for each matching live journal event, with that
event's `phux watch --json` line on stdin:

```sh
phux on command_finished --target @7 -- jq -r '"\(.terminal) exited \(.exit_code)"'
```

No shell expansion. Handlers run one at a time, with only `PATH` inherited
and a 30-second limit. It is a live subscription, not a queue: no history,
no reconnect; a gap, disconnect, or handler failure exits
nonzero. It follows one pane, so server-wide events such as
`session_created` are refused (exit 2). Run only handlers you trust and
treat event fields as data. For server-side rules, use [hooks](./hooks.md).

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

`phux ls --json --process` adds each terminal's `process`, the same object
`phux resource show --json` reports: `child`, `foreground` (the tty's
process group `pgid`, leader `start_ms` and `name`), `cwd`, `prompt`, and
`exit`. An exited pane has `exit` set and a `null` `foreground`;
`process: null` means the server could not read it. It costs one request per
pane.

```sh
phux ls --json --process | jq -r '.resources[] | select(.process.foreground) | "\(.id) \(.process.foreground.pgid) \(.process.foreground.start_ms)"'
```

### Child panes

A pane spawned from inside another is its child: `phux spawn` and MCP
`phux_spawn` record the pane they [run in](./which-pane.md) as its `parent`; `--parent @N` names
another and `--parent none` none. A named-session spawn records a parent only
with `--parent`. `phux ls --json` lists the `parent`, and the desktop sidebar
folds children under it. The parent is `phux.parent/v1` pane metadata;
closing it closes nothing, and children keep naming it.

### Unseen marks

The server marks a pane when something happens in it that nobody saw: it
printed (`output`), rang its bell (`bell`), or its agent went from working or
blocked to done (`finished`). `phux ls --json` lists the strongest as the
terminal's `unseen`, and omits it once someone has looked:

```sh
phux ls --json | jq -r '.resources[] | select(.unseen == "finished") | .id'
phux seen @7             # or a session, tab or #tag
```

A look clears the mark on every client, and a pane shown by any client
collects no mark. The terminal UI draws it on sidebar tab and agent rows;
<kbd>C-a</kbd> <kbd>v</kbd> (`next-unseen`) visits waiting panes, then those
that finished or rang, then those that printed, oldest first within each.
Marks survive `phux upgrade`, not a server restart. They are `phux.unseen/v1`
pane metadata; clients showing panes report `phux.in-view/v1` (`true` or
`false`) after attaching.

**Destructive verbs ask.** `kill`, `rm`, `detach`, `approve` and
`signal interrupt|terminate|kill` ask on a terminal; without one they exit 2
(`confirmation_required`) unless you pass `--yes`. Every state-changing verb
takes `--json`.

`phux notify-mode TARGET unread-only` leaves a pane its marks and counts and
takes its toast, sound and system notification; `off` takes the counts too, and
`on` brings all of it back. It is for every client, stays over restarts, and
`phux ls` shows it (`notices` in the JSON). An approval is still told, a
question asked in the pane is not. What phux 1.x muted is not muted in 2.0.

## Notes

`phux notify` tells the person something without writing into a pane:

```sh
phux notify --level warn "deploy 90%" "us-east still rolling"
```

The app and the terminal UI show it as a toast; an out-of-sight `warn` or
`error` also raises a notification, per `[notifications]` in
[config](./reference/config.md). Each note replaces the pane's last one and
is stored as `phux.note/v1` pane metadata. `phux resource show --json` lists
the pane's last five as `notes`, one per `--id`. A pane may post five notes
at once, then one a second; the server silently drops the rest. A pane's
OSC 9 and 777 become its note too, marked `"notify": true` so it notifies
out of sight like a `warn` note, unless `[notifications] from-programs = "off"`
([program protocol](./program-protocol.md#relationship-to-other-sequences)).

## Asking the person a question

`phux pick api web` shows a list and prints the one they choose. Handle the case
where they close it without choosing.

## The clipboard

Inside a pane, `phux clipboard copy` puts standard input on the clipboard of
the person typing there, on their machine, and `phux clipboard paste` prints
it, even when the pane runs on another host. The attached client treats them
as the pane's own OSC 52 write and read, so `defaults.clipboard-write` and
`defaults.clipboard-read` apply, with the same prompt
([clipboard](./program-sequences.md#clipboard-osc-52)). A paste exits 1 when
the read is denied or declined. On a 2.0 server a copy does too, and so do both
when no person's client has the pane in front. Shims make `pbcopy` and `pbpaste` use them:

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

Branch on `error.code` (see `error_codes` in `phux --capabilities --json`);
`cli_error` is the fallback. `exit_code` is the process status. `error` may
also contain `auto_start_error`, `cause_code` or `recovery`. Pending warnings
appear in the top-level `warnings` string array. On success or once stdout
starts, warnings can appear as plain text on stderr.

See [JSON results](./json-results.md) for command-specific fields, failure
receipts and retry rules. Keep stdout and stderr separate.

## Exit codes

`run` passes through child [exit codes](./reference/exit-codes.md), with
`run` timeout as 125.

## Call phux from a program

`phux agent list --json` reads agent state. On success, read `agents` and
`schema_version` from stdout. On failure, read the JSON object on stderr and
branch on `error.code`
([JSON output and errors](./scripting.md#json-output-and-errors)).
`phux status --json`, `phux ls --all --json` and `phux doctor --json` print
their document even when no server runs.

Other ways in:

- **MCP:** register `phux mcp` as a stdio server; `phux mcp --schema` lists
  the tools ([MCP](./agents.md#mcp)).
- **After a lost reply:** `--idempotency-key` makes a command safe to send again
  ([open a terminal only once](./durable-terminals.md)).
- **The socket:** framing and handshake in [protocol](./protocol.md), every
  frame in [`wire-schema.json`](./spec/wire-schema.json); `phux runtime-info
  --json` prints this binary's protocol and capabilities.
- **Skills:** `phux skill setup` points each installed agent at `phux skill`
  ([skill setup](./agent-reference.md#skill-setup)).

## Run without a terminal

`phux`, `phux attach`, and `phux new` without `--json` need a terminal on
stdin and stdout; without one they exit 1. Scripts use `phux new --json`.
`phux ls` and `phux spawn` never start a server; `phux server --ensure` and
`phux new` do.

Inside a pane, `PHUX_TERMINAL_ID` is your own pane and `PHUX_SOCKET` its
server. Don't send keys to your own pane. Attaching back to the same server
from inside it is refused (exit 2) unless `PHUX_ALLOW_NESTED` is set.

## On a 2.0 server

On the `blood` channel `phux` starts a 2.0 server. Its socket is called
`phux2.sock` unless `--socket` or `PHUX_SOCKET` names another. One called
`phux.sock` belongs to a 1.x server, which the two still reach. A script written for 1.x runs
there as it is, but for these. A flag that a command does not take there is
refused by name with `unsupported_server`, exit 2.

| On 1.x | On 2.0 |
| --- | --- |
| `ls --json`: `resources[]`, `terminals[]`, a session's `panes` | `blocks[]`, each with `id`, `at` (`@N`), `creator`, `flavor`, `state`, `program`, `directory`. `schema_version` is 5. `computers[]` has the linked ones: `name`, `reachable`, `error` if not, `sessions[]`; it is empty with `SESSION` |
| `ls --process`, `ls --all` | `program` and `directory` are there without a flag. `--all` adds to `computers[]` those you added |
| `resource show --json` | `resource`, `kind`, `session`, `title`, `cwd`, `lifecycle`, `exit`, `controller`, `sized_by` and `ports` are the same; the rest is under `block` |
| `resource wait`: `cursor`, `--after` | Ask again: the answer stays for as long as the pane is kept |
| `resource methods`: `facet` | `effect` |
| A command without a target | One that only looks takes the pane in front, else the one last shown to you, and names it. One that writes, types or ends takes its own pane or refuses; `notify` also takes the pane in front |
| `work:1`, `work:1.0`: a tab's number | `work:logs`, the tab's name, or a key |
| `phux restore`, `phux relaunch` | Start shells again, and agents whose conversation phux knows. Any other command waits for a person: Enter in the pane, or `phux relaunch --approve-raw @N` outside of phux |
| `watch` words `agent_state`, `dirty`; `seq`, `--after` | [Events of a 2.0 server](./resource-kinds.md#watch-events) |
| `notify --id` | Each note stands by itself |
| `%claude` for an agent that phux found by its screen | Only one that has a name, from a hook, `agent set` or `rename`. `agent list` has the others under `@N` |
| `agent set --state` | Refused. The hook of an agent says it with `agent report-state` |
| `ask`: the answer is typed into the pane | [`ask --wait`](./building.md#read-and-answer-asks) prints it, and nothing is typed |
| Metadata keys such as `phux.note/v1` | A key that begins with `phux.` is the server's own there. A plugin's keys begin with its id |
| `whoami --json`: `grant`; `status --json`: `features` | Not there yet |
| `api`, `fleet`, `pane`, `perf`, `process`, `terminal`, `agent doc` | [Gone, with what to do instead](./compatibility.md#commands-of-phux-1x) |
| `credentials`, `--acp` | [Not there yet](./compatibility.md#not-in-phux-20-yet) |
| [terminal-browser](./clients.md#terminal-browser) splits | `spawn --app chrome --browser URL` |

[Hooks](./hooks.md), startup sidecars, actions and
[Lua scripts](./lua.md#plugin-event-scripts) get the same variables on both, and
a plugin keeps its state directory.

## Durable terminal creation

<a id="lost-replies-and-retry-scope"></a>
<a id="headless-process-refusals"></a>
<a id="exact-execution-results"></a>

If your program may crash or lose a reply halfway, create terminals so that you
can ask later what happened: [open a terminal only once](./durable-terminals.md).
