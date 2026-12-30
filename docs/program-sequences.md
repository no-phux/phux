---
group: build
order: 2
---

# Program sequences and agent reports

Programs can set pane titles, ask questions and report progress through terminal escape sequences.

See [OSC 7501](./program-protocol.md) for program status and
[notation](./program-protocol.md#conventions) for how to read the examples.

## Titles (OSC 0 and 2)

`OSC 0 ; text ST` and `OSC 2 ; text ST` set the pane title. On change phux
sends `title_changed` to `phux watch` and MCP, runs title
[agent rules](./agent-reference.md#agent-states), and checks for a
[`phux-ask` question](#questions-the-phux-ask-title). Empty means no title,
no length limit. A user-given tab name wins. OSC 1 does nothing; `CSI 21 t` is
not answered.

## Questions: the phux-ask title

```
title       := "phux-ask" ["[" id "]"] ":" question ["?s=" suggestions]
id          := any characters except "]"
suggestions := answer ("|" answer)*
```

- Question runs from `:` to the first `?s=`; suggestions split on `|`, empty
  dropped, order kept. `phux-ask` without `:` is not a question; any other
  title withdraws it.
- phux sends clients at most 16 suggestions of up to 512 bytes, each as one line
  with single spaces. That text is what an answer types.

```sh
printf '\033]2;phux-ask[deploy-7]:Deploy v2.4.1 to production??s=yes|no\033\\'
```

phux raises an `asked` event and notifies. `phux agent answer --id deploy-7
--choice 1 @7` pastes answer plus Enter and refuses a question without an id.
A program SHOULD use a new id per question. `phux ask` raises the same question
without a title, outranks it, and lasts until `phux agent answer` answers it,
the pane's agent record moves to `working`/`done`/`unknown` or clears, or the
pane closes; prefer the title when possible.

The answer to a title is typed only if a known agent set it,
and that same process still has the terminal and reads keys. Any other program
asks with [`phux ask --wait`](./building.md#read-and-answer-asks) and reads the
answer itself.

## Shell integration (OSC 133)

| Mark | phux does |
| --- | --- |
| `OSC 133 ; A ST` | At a prompt; ends `working`/`blocked` [program status](./program-protocol.md#states) records. |
| `OSC 133 ; B ST` | At a prompt, reading input. [Alt and a click](./keys.md#click-in-a-command-line) move the cursor from here on. |
| `OSC 133 ; C ST` | `command_started` event. |
| `OSC 133 ; D [; code] ST` | `command_finished` with exit code (shown by the `exit` widget); rechecks the pane folder. No code clears the last one. |

Extra parameters (`aid=`) are ignored. `phux wait --output-only`, `phux
snapshot --cells`, and command events need these marks. Load with `phux config
shell-integration SHELL` or `defaults.shell-integration = true` to inject them
into every new pane's default shell ([config
reference](./reference/config.md)). bash before 4.4 marks prompts and exit
codes but not command starts, and fish before 4 does not mark `B`.

## Progress (OSC 9;4)

`OSC 9 ; 4 ; state ; percent ST` (state `0` remove, `1` set, `2` error, `3`
indeterminate, `4` paused). phux keeps the last one per pane only for agent
rules matching the `osc-progress` region; a full reset sets `0`.

## Clipboard (OSC 52)

**Writes.** `OSC 52 ; selection ; base64 ST`, OSC 1337 `Copy`, and OSC 5522
writes set the user's clipboard whatever the selection letter. Only the last
write per output chunk counts, only from live output of the focused pane, as
UTF-8 `text/plain` up to 1 MiB decoded; replays and clears are dropped.
`defaults.clipboard-write` is `allow`, `ask`, or `deny`. The TUI forwards the
write as OSC 52 to the user's terminal; the desktop app sets its own clipboard.

**Reads.** `OSC 52 ; c ; ? ST` gets no reply by default; a program MUST NOT
wait without a timeout. `defaults.clipboard-read` is `deny`, `ask`, or
`allow`. Only live output of the focused pane in a focused window counts, at
most one prompt per pane per 3 seconds. Only selection `c` (and `p` where a
primary selection exists) is answered. The controlling client sends
`CLIPBOARD_REPLY`; the server writes `OSC 52 ; c ; base64 ST` to the asking
pane only, from a client allowed to type there, and audits `clipboard.read`
without the text ([Security](./security.md)). Peers without `CLIPBOARD_READ`
never answer.

`phux clipboard` prints no sequence. It asks the client that has
the pane in front, by its own request (`host.clipboard_copy` and
`host.clipboard_paste`), which works for a block of any kind and tells the
program what became of it. The same two settings decide. A question whose
program has ended stays until it is answered, and the answer goes nowhere.

## Working folder (OSC 7)

Not read. phux asks the OS for the pane process's folder when a command
finishes and when output goes quiet.

## Pane icon (OSC 1337 SetUserVar)

```sh
printf '\033]1337;SetUserVar=phux_icon=%s\007' "$(printf '🦀' | base64)"
printf '\033]1337;SetUserVar=phux_icon=\007'   # remove
```

Value is base64 of 1–32 UTF-8 bytes with no space, control, or direction
override. Empty removes it; an invalid value or another variable changes
nothing. It lasts until changed or server restart, is published as `icon` in
`phux.pane-occupant/v1`, and wins over [`[[icons]]`](./client-options.md#pane-icons)
config.

## Cursor colour (OSC 12 and 112)

A pane's `OSC 12` cursor colour shows while focused: the desktop app draws it,
the TUI passes it to your terminal. `OSC 112`, focusing a pane that set none,
and detaching restore the terminal's own colour. A client whose panes never
set one writes nothing.

## Notifications and the bell

OSC 9 (other than `9;4`) and OSC 777 ring the pane bell and become its
[note](./scripting.md#notes), notifying while out of sight.
`notifications.from-programs = "off"` keeps only the bell; OSC 99 is ignored.
For an agent, report state instead and phux notifies per `[notifications]`.
A BEL outside a control string is one `bell` event per output chunk; it does
not ring the user's terminal or mark the pane.

## Focus reports (DEC 1004)

After `CSI ? 1004 h`, a pane gets `CSI I` when it becomes the input pane
(never while off screen) and `CSI O` when it stops, including on detach and
window-focus changes.

## Replies phux sends

| Query | Reply |
| --- | --- |
| `OSC 7501 ; ? ST` | [Feature detection](./program-protocol.md#feature-detection) |
| `CSI c` | `CSI ? ... c` |
| `CSI > q` | `libghostty`; do not detect phux by this. |
| `OSC 10 ; ? ST`, `OSC 11 ; ? ST` | Colours of the terminal or app that used the pane last |
| `CSI ? 996 n` | `CSI ? 997 ; 1 n` on a dark background, `; 2 n` on a light one |
| `CSI 14 t`, `CSI 16 t`, `CSI 18 t` | Pane size; cell size 8x16 when unknown |

After `CSI ? 2031 h`, a pane gets `CSI ? 997 ; 1 n` or `; 2 n` when those
colours change.

Not answered: `CSI 21 t`, ENQ. OSC 52 reads follow
[Clipboard](#clipboard-osc-52).

## The agent record

`phux.agent/v1` is a JSON object on each pane:

| Field | Value |
| --- | --- |
| `name` | Required; blank means no record. A `name` equal to `kind` is made unique (`claude`, `claude-2`). |
| `kind` | A slug such as `claude`. |
| `state` | `unknown`/`idle`/`working`/`blocked`/`done`; unknown words read `unknown`. |
| `attention` | `none`/`low`/`normal`/`high`; unknown reads `normal`. Absent: `blocked` high, `working` normal, `done`/`unknown` low, `idle` none. |
| `session` | Free-form label. |

phux writes it from the best evidence; `phux agent set` writes it directly. It
records what a program claims, not who it is.

### Precedence

The first available source wins:

1. `idle`/`working`/`blocked`/`done` declared by `phux agent set --state` or
   MCP `phux_agent_set`.
2. A live agent session fed by `phux agent emit`.
3. [OSC 7501 program status](./program-protocol.md#how-phux-shows-program-status).
4. Hook reports from `phux agent report-state`. `blocked` and `done` stand until the
   next report, an answer or typing in the pane, the end of the program, or a
   screen that a rule knows. A busy title or progress hides that screen. It ends
   `done`; it ends `blocked` only once someone clicked or a program typed there,
   or if there was none for three seconds. An idle progress ends neither.
5. Foreground program and screen matched against agent rules.

### Commands a program can run

No target, or `.`, is your own pane; outside every pane it is the focused one.
Up to 0.191 it was always the focused pane, so a key binding that relied on
that now has to name the pane.

```sh
phux agent set --name deploy --kind terraform --state working
phux agent clear
```

- `set` replaces the whole record (last writer wins) but keeps `kind` when
  `--kind` is omitted. Omitting state or setting `unknown` allows detection.
  Clear a declaration before exiting. If phux confirms the agent is gone, it
  can reset `state` to `unknown` and clear `attention` while keeping `name` and
  `kind`. `set` and `clear` read back and exit 1 (`agent_record_unconfirmed`)
  when the write did not land.
- `phux agent report-state` is for hooks; `phux agent session open` plus
  `phux agent emit` feeds a session
  ([agents](./agent-reference.md#agents-without-an-integration)); `phux ask` raises a
  question.
- **`report-state` and `emit` change the record only for programs phux's rules
  recognize.** Others use OSC 7501 or `phux agent set`.
- Only a local connection (this machine's socket or localhost) can feed an
  agent session; remote peers are refused.
