---
group: build
order: 1
title: Program Status Protocol (OSC 7501): report status from any program
description: phux supports OSC 7501, the escape sequence a program writes to report its status: working, blocked, done, or error.
---

# Program Status Protocol (OSC 7501): report status from any program

A program in a phux pane reports status by writing one escape sequence to its
terminal: no library, socket, or hook.

```sh
printf '\033]7501;state=blocked:kind=permission:app=mytool:title=ZGVwbG95\033\\' > /dev/tty
```

`title` is base64 (`printf deploy | base64`). phux uses it as the pane's agent
name and `app` as its kind, so the pane above is `%deploy`, `blocked`, in the
sidebar, agents view, and `phux agent list`. Without `title`, the name is the
kind made unique (`%mytool`, `%mytool-2`). Every report replaces its record,
so send the same keys each time. Other
sequences and `phux agent` commands are in [Program
sequences](./program-sequences.md).

## Conventions

MUST/MUST NOT/SHOULD/MAY follow RFC 2119/8174 and only when capitalized.
Undefined behavior is not part of the contract.

| Name | Bytes |
| --- | --- |
| `ESC` | `0x1B` |
| `OSC` | `ESC ]` (`0x1B 0x5D`) |
| `ST` | `ESC \` (`0x1B 0x5C`) or `BEL` (`0x07`) |

A **pane** is one phux terminal and its PTY. A **program** writes to it. A
**report** is one OSC 7501 sequence; a **record** is what phux stores.

## Detecting phux

phux sets `PHUX_TERMINAL_ID` (`7` for `@7`) and `PHUX_SOCKET` in every local
pane. A program finding both MAY run `phux` with target `@$PHUX_TERMINAL_ID`.
`PHUX_TERMINAL_SERVER` is the socket of the server that gave this number, also
where somebody sets `PHUX_SOCKET` to another one.
Panes also get `TERM_PROGRAM=phux`, `TERM_PROGRAM_VERSION`,
`COLORTERM=truecolor`, and `TERM` from `defaults.term` (`xterm-phux` once
`phux terminfo setup` installed it, else `xterm-256color`). Outer terminal
identity (`ITERM_SESSION_ID`, `LC_TERMINAL`, `KITTY_WINDOW_ID`,
`WEZTERM_PANE`, ...) is dropped; an explicit `TERM_PROGRAM` wins. Writing OSC
7501 requires none of these.

An [ACP worker](./acp.md) gets its parent's `PHUX_TERMINAL_ID`, a delegated
`PHUX_SOCKET`, `PHUX_BIN`, and `PHUX_AGENT_REPORTING=0`; only
`PHUX_AGENT_TRANSCRIPT` and `PHUX_AUTO_SPAWN_EXIT_AFTER_IDLE` pass through
among other `PHUX_*` names, and `OSC7577_TOKEN` is dropped. Native launch
recipes cannot set `PHUX_SOCKET`, `PHUX_TERMINAL_ID`, or any `PHUX_NATIVE_*`
variable; the host reads `PHUX_NATIVE_HOST_SPEC`, `PHUX_NATIVE_AGENT_ID`,
`PHUX_NATIVE_ACTIVATION`, and `PHUX_NATIVE_BINDING`. Keep these out of logs.

## Program status (OSC 7501)

phux implements revision 0.4 of the
[Program Status Protocol](https://www.superlogical.com/rex/docs/build/program-status)
with libghostty's parser.

### Syntax

```
OSC 7501 ; pairs ST        report
OSC 7501 ; ? ST            feature detection

pairs    := pair (":" pair)*
pair     := key "=" value
key      := [a-z]+
value    := [A-Za-z0-9_.,+/=-]*
```

- Whitespace around key/value is removed. Keys and values are case-sensitive.
- A malformed pair (no `=`, bad byte) is skipped and the rest applies, except
  malformed `id`, which discards the report. Unknown keys are ignored; last
  well-formed value wins.
- `title` and `msg` are standard base64 UTF-8 (padding optional); decoded text
  MUST NOT contain controls (`U+0000`-`U+001F`, `U+007F`, `U+0080`-`U+009F`).
- A report is silently discarded whole when it breaks a [limit](#limits), has
  missing/unknown `state` or invalid `id`, or the selected `title`/`msg` fails
  base64/UTF-8/control checks.
- CAN (`0x18`) or SUB (`0x1A`) cancels the sequence.

### Records and ids

```
id      := segment ("/" segment)*
segment := [A-Za-z0-9_.+-]{1,32}
```

- No `id` addresses the **root record**; each report replaces its record
  completely (missing keys are removed).
- An `id` breaking the grammar (`id=`, `id=/a`, `id=a//b`, `id=a,b`, `id=a@b`,
  segment >32 bytes, >8 segments) discards the report even when another `id`
  pair is valid. It never falls back to root, so a `state=clear` with a bad id
  cannot remove every record.
- `build/test` is a child of `build`, `build` of root; a parent need not exist.
  The tree is used only for clearing and `app` inheritance.
- Records belong to the pane, not a screen: alternate screens and `DECSTR`
  keep them; `RIS` (`ESC c`) removes all. They survive `phux upgrade`,
  replayed in order.

### States

| `state` | Meaning | Kept until |
| --- | --- | --- |
| `idle` | Waiting for the user's next instruction. | Replaced, cleared, or reset. |
| `working` | Running; may carry `progress`. | Replaced, cleared, reset, process exit, or shell prompt (OSC 133 `A`). |
| `done` | Finished; result ready. | Replaced, cleared, or reset. |
| `blocked` | Needs the user; `kind` says what, `msg` why; may carry `progress`. | Same as `working`. |
| `error` | Failed and stopped. | Same as `done`. |
| `clear` | Not a state; removes addressed record and descendants, or every record with no `id`. | |

No record expires with time; at the record limit any state can be evicted.
After a user interrupt report `idle`. Before exiting on completion a program
SHOULD report `done` or `error`.

### Keys

| Key | Value | Notes |
| --- | --- | --- |
| `state` | `idle`/`working`/`done`/`blocked`/`error`/`clear` | Required. |
| `id` | see [Records and ids](#records-and-ids) | Absent: root record. |
| `kind` | `permission`/`question`/`auth` | `blocked` only; unknown is absent. |
| `progress` | integer `0`–`100` | `working`/`blocked` only. Leading zeros OK; `101`, `-1`, `4.5` absent. Absent = indeterminate. |
| `app` | `[A-Za-z0-9_.+-]{1,32}` | Stable program id; invalid absent; inherits nearest ancestor's when read. |
| `title` | base64 UTF-8 | Short label; active record's is the pane's agent name; empty absent. |
| `msg` | base64 UTF-8 | One line of status; shown, never interpreted; empty absent. |
| `resume` | `[A-Za-z0-9_.+,/=-]{1,256}`, not starting `-` | phux extension; see [Resume (legacy)](#resume-legacy). |

### Limits

Limits count bytes. phux checks every key/id/app/title/msg length before
choosing values, and decodes only the last matching `title` and `msg`.
`state=done:msg=AA==:msg=T0s=` gives `OK`; swapping the messages discards the
report (decoded NUL).

| Item | Limit |
| --- | --- |
| Whole sequence, `OSC` through `ST` | 4096 with `ESC \`; 4095 with `BEL` |
| Key | 16, including unknown keys |
| `msg` | 2732 encoded, 2048 decoded |
| `title` | 256 encoded, 192 decoded |
| `app` | 32 |
| `id` | 128 total, 32 per segment, 8 segments |
| Records per pane | 256; a new id evicts the least recently updated record. Repeating an identical valid report refreshes recency. |

### Feature detection

```
program → OSC 7501 ; ? ST
phux    → OSC 7501 ; ?:states=idle,working,done,blocked,error:kinds=permission,question,auth ST
```

phux replies with the query's terminator in byte order with its other replies:
a program sending `CSI c` right after the query and getting the DA reply first
is on a terminal without the protocol. A query creates no record. Detection is
optional; a program MUST ignore unknown reply pairs.

### How phux shows program status

Records rank by state (`blocked`, `error`, `done`, `working`, `idle`), then
most recent update. When root is `idle`, all `working` children rank below
every `idle` record. The first is the **active record** and supplies defaults
for the pane's [agent record](./program-sequences.md#the-agent-record):

| Agent record field | From |
| --- | --- |
| `name` | Active `title` with invisible formatting removed, else `app`, else `Program`. |
| `kind` | Active `app`, else `program`. |
| `state` | Active `state`; `error` becomes `done`. |
| `attention` | `high` for `error`; otherwise derived from `state`. |

An explicit name or kind overrides the default; an explicit name can preserve
its attention across updates. A declared state and live agent session outrank
OSC 7501; while a pane has any record, phux ignores screen rules and `phux
agent report-state` ([Precedence](./program-sequences.md#precedence)). When the
last record goes, the projection is removed, or set to `unknown` if name/kind
was declared.

`phux resource show --json @7` returns `program_status`: `null` or the
`phux.program-status/v1` summary. `record_ids` lists ids in rank order; only
`active` has the full record. Without `--json`, a null status is omitted and
bidirectional controls are stripped from display. Example:
`{"record_ids":["","build"],"active":{"id":"","state":"blocked"}}`. The server
stores each record at `phux.program-status.record/v1/<id>` (root id empty)
with `id`, `state`, and when present `kind`, `progress`, `app` (after
inheritance), `title`, `msg`. Clients cannot write these keys.

### Resume (legacy)

`resume` is a legacy phux extension of OSC 7501. The foreground-job check
ignores the shell, a background job, and a grandchild, and OSC 133 `A` does
not clear a stored token; `cat`, `ssh`, or `less` can still plant one as the
foreground job, and an empty `resume=` from any writer can withdraw it. Prefer
[OSC 7577](#program-resume-osc-7577). `resume` is an opaque token that lets
`phux restore` relaunch the pane with a configured command for that `app`:

```sh
printf '\033]7501;state=working:app=notes:resume=%s\033\\' "$id" > /dev/tty
```

```toml
[[restore.program]]
app = "notes"
command = ["notes", "${PHUX_RESUME_TOKEN}"]
```

- A token counts only when the same report carries a valid `app` and the
  foreground job, read then, may set it: its process-group leader must be a
  direct child of the pane's shell (parent is the pane process, not the
  shell). A pane with no shell accepts one only while its own process is
  foreground. A failing check or invalid token ignores the report and keeps
  the previous token; `resume=` withdraws it; a report without `resume` changes
  nothing. Where process queries have no answer (other than Linux/macOS), the
  check fails closed.
- phux reads the last `app` and `resume` even from a discarded status report.
  A pane holds one token, independent of record `id`.
- phux forgets the token when withdrawn, when the setting job exits (a stopped
  job is alive and keeps it), and when the pane process exits with a status
  while the server runs. OSC 133 `A` does not forget it, even in one burst; a
  signal or unknown exit keeps it; server shutdown records no forget. It
  survives stop, upgrade, kill, and reboot when not forgotten.
- At relaunch, a matching entry runs `command` in the recorded directory
  instead of the recorded command, with no shell: each element exactly
  `${PHUX_RESUME_TOKEN}` becomes the token. No entry: start as before. An
  agent integration's own resume takes precedence.
- Each `app` must be unique and match `[A-Za-z0-9_.+-]{1,32}`. `command` starts
  with a nonempty program name and puts `${PHUX_RESUME_TOKEN}` as the entire
  value of at least one later argument. Embedding it in the program name or an
  option such as `--id=…` fails validation.

### Security

Everything in a report is untrusted; any process that can write the pane can
send one, and records describe the pane, not a process.

- Controls are refused; `title` and `msg` are never markup. Invisible
  formatting is stripped from agent names and human output; stored records and
  `--json` keep raw text.
- phux writes back only the feature-detection reply, which carries nothing from
  a report.
- Anyone reading pane metadata, including admitted remote clients, can read
  records. Keep secrets out of `msg` and `title`.
- A `resume` token is not a secret: ordinary pane output, stored unprotected
  on disk and passed in argv. A foreground job can plant it; any writer can
  clear it. When `program-resume` is on, a trusted OSC 7577 record decides the
  relaunch instead.
- A `[[restore.program]]` command MUST treat the token as untrusted (it may
  hold `/` and `..`): look it up among things it created; never open it as a
  path or evaluate it (`sh -c`). phux guarantees only its shape.

### Examples

```sh
printf '\033]7501;state=working:id=us-east:progress=40\033\\'
printf '\033]7501;state=blocked:kind=auth:app=brew:msg=UGFzc3dvcmQgcmVxdWlyZWQ=\033\\'  # "Password required"
printf '\033]7501;state=clear:id=us-east\033\\'   # one subtree
printf '\033]7501;state=clear\033\\'              # every record
```

### Relationship to other sequences

- **OSC 9;4** feeds agent rules only and never becomes a record; a program MAY
  send both.
- **OSC 9 and 777** ring the pane's bell and become its
  [note](./scripting.md#notes). **OSC 99** is ignored.
- **OSC 133 `A`** ends `working` and `blocked` records.
- **OSC 0 and 2** set the pane title; OSC 7501 `title` labels a record without
  touching it.

## Program resume (OSC 7577)

OSC 7577 reports the command to bring a program back after a crash, `phux kill
--server`, or reboot. It does not replace a hot upgrade (`phux upgrade` keeps
the process). The report is a hint; phux stores it and runs it only when every
check passes.

A report is `OSC 7577 ;` pairs `ST`. The body ends with `mac=`, a SHA-256 of
the bytes before that key, a colon, and the pane's `OSC7577_TOKEN`. phux checks
the MAC and `time` (within 60 seconds of its clock, and not earlier than the
last report accepted for that pid) before decoding anything else; failure is
ignored. A report passing both that then breaks grammar is rejected and that
owner's record removed.

phux sets `OSC7577_TOKEN` in the first process's environment when
`program-resume` is on, nowhere else (not metadata, `--json`, or logs). Each
pane mints a token each start; `phux upgrade` carries it so a later report
verifies.

phux stores a record when MAC, time, and grammar pass. It is trusted only when
the reported PID matches the terminal's foreground PGID, its start time is
available, and it is a same-uid direct child of the pane's shell; otherwise
untrusted. A record clears only by `clear=1` or when its owning process exits.
OSC 133 `A`, RIS, DECSTR, and alternate screen do not clear it.

```toml
[restore]
program-resume = true
program-env = ["AWS_PROFILE"]

[[restore.trust]]
command = "nvim"
```

`program-resume` is off by default. `[[restore.trust]]` has no built-ins. Each
`command` names one executable, bare (`nvim`) or absolute (`/usr/bin/nvim`),
matched exactly against the first argument. Config validation rejects
duplicates, empty names, C0/DEL/C1 controls, `/`, bare names starting `-`, and
relative paths containing `/`.

A record runs only when trusted, its first argument is listed, its cwd exists,
it has not already been tried, and phux is not root. It runs the reported argv
with no shell, as the same user, copying the reporter's `CLAUDE_CONFIG_DIR`,
`CODEX_HOME`, `OPENCODE_CONFIG`, and any `[restore] program-env` variable from
when the trusted report was accepted; no other variable. When the command
exits, the pane's shell starts in its place, in the same directory. An
untrusted record or missing directory starts a shell instead. `tried` is saved
before start, so a crash during resume does not retry. Precedence: agent
integration resume, trusted OSC 7577 record, legacy `resume=`, shell.

A 2.0 server also reads which conversation an agent's own report names, as Codex
sends it, and starts that agent through its integration. None of the reported
command runs then, so it needs no `[[restore.trust]]` entry; `program-resume`
has to be on.

`phux ls -l` and `phux restore --dry-run` show the command with controls and
bidirectional overrides escaped. Use `phux doctor --reboot` for a redacted
preflight of **running** panes. A program wanting to resume again must send a
new report after it starts; an existing shell cannot acquire a token
retroactively. phux passes the reported argv directly, with no shell and no
shell startup files, keeping an argument such as `$(reboot)` as text.
