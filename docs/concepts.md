---
group: start
order: 3
nav: Core concepts
---

# Concepts

The server runs your programs. A client displays them and sends input.
Detach the client and the same programs keep running on the host.

```text
server ── session "api" ── tab 0 ── pane @1  (your shell)
   │                     │        └─ pane @2  (cargo watch)
   │                     └─ tab 1 ── pane @3  (claude)
   └──── session "notes" ─ tab 0 ── pane @4

clients: terminal UI, desktop app, phone, every `phux` command
```

## Server

For local work you need no account or network connection. By default,
clients running as your user share a background server on a
[Unix socket](./reference/files.md#socket). `phux` and `phux new` start it;
read-only commands such as `phux ls` report that none is running instead.
`phux status` shows its pid, uptime, and clients.

Any process running as you can control that socket. To connect from another
device, configure [remote access](./remote.md).

## Sessions, tabs, and panes

- A **pane** is one terminal: a program and its screen. It closes when its
  program exits, unless `[defaults] retain-on-exit = true`.
- A **tab** holds panes, split side by side or stacked. `api:0` selects
  tab 0 in `api`. The action `new-tab` also accepts the tmux spelling
  `new-window`.
- A **session** is a named set of tabs, usually one per project. A session
  you create stays, empty, until you end it (`phux kill`). The session bare
  `phux` starts, and one from `phux new --ephemeral`, ends with its last
  program.

`phux lock NAME:G` stops every client from closing a tab until
`phux unlock`.

`phux new NAME` refuses an existing name, even with `--ephemeral`.
`phux attach NAME` requires an existing session. With `defaults.attach-session`
set, an unnamed attach reuses the configured session or creates it once.
An older server that can't do this safely refuses the request.

`phux worktree open` likewise reuses the worktree's session or creates a
persistent one. A pane may still be starting when the command returns.
If the result is uncertain, check `phux ls` before trying again.

## Resources

`phux ls --json` lists resources and their parents. A pane can also have
documents attached to it. For example, a browser **page** can publish both
an accessibility tree for reading controls and a pixel surface for seeing
the page. `observe@window` lets a client see individual app surfaces.
A mirrored **display** can expose every visible app on that screen.

Choose the narrowest view that covers the task. Permission to observe a
terminal does not grant access to a display. See [resource kinds](./resource-kinds.md)
and [mirror permissions](./security.md#pages-windows-and-displays).

## Clients

The terminal UI, [desktop app](./clients.md#desktop), phone,
[MCP server](./agents.md#mcp) and commands such as `phux snapshot` are
clients. Each sees the part of the server its credentials permit.

When several clients show one session, the smallest view sets each pane's
size by default; `[defaults] window-size = "active"` sizes it for the client
you used last. A client can lock its view size (`phux attach --lock-size`, or
Lock view size in the palette): while it is attached, other clients see its
panes letterboxed or cropped instead of resizing them.
A letterboxed pane in the terminal UI names the client that sized it, such
as "Sized by phux-rune's phone"; Lock view size takes the size back.

## Hosts

A host is another machine running its own server that this machine knows
how to reach. No account or hosted service sits in between.

```sh
phux host add me@mini   # once, over SSH
phux attach mini
phux ls --all           # sessions here and on every host
```

## Targets

A target names what a command acts on. `phux help targets` prints the
full grammar (tabs, tags, agents, keys, linked machines); for example:

| Target     | Means                                   | Example                       |
| ---------- | --------------------------------------- | ----------------------------- |
| `name:G.P` | pane `P` of tab `G` (numbers from 0)    | `phux send-keys work:1.0 C-c` |
| `name:label` | a uniquely labeled pane in a session | `phux snapshot work:tests`    |
| `@N`       | a pane by id                            | `phux run @7 'cargo test'`    |
| `%name`    | the pane a named agent runs in          | `phux wait %reviewer`         |

Use `phux rename @N LABEL` to label a pane. A unique label works on its
own, or with a session prefix. Existing session and tab names take
precedence. If several panes share a label, prefix it with the session name
or use an explicit pane id.

## Names, ids, and keys

- A **name** (`work`, `work:1`) is for people and can be renamed.
- A **pane id** (`@7`, `$PHUX_TERMINAL_ID` inside the pane) names a pane
  that exists now. It survives a server restart, but can be reused after the
  pane is gone. Use ids in scripts.
- A pane's environment says it runs in phux: `TERM_PROGRAM=phux`,
  `TERM_PROGRAM_VERSION`, `PHUX_TERMINAL_ID` and `PHUX_SOCKET`. Variables
  naming the terminal the server was started from (`ITERM_SESSION_ID`,
  `LC_TERMINAL`, `KITTY_WINDOW_ID` and the like) are left out.
- A **key** (`^3f9a2c`, shown by `phux ls -l`) is the lasting identity of a
  session or pane.

`phux relaunch` or `phux restore` starts a new run in the same pane: same
key, new process.

## What survives what

| Event                                        | Programs     | Sessions, tabs, panes | Scrollback |
| -------------------------------------------- | ------------ | --------------------- | ---------- |
| detach, close the terminal, lose SSH         | keep running | kept                  | kept       |
| a client crashes                             | keep running | kept                  | kept       |
| `phux update` or `phux upgrade`              | keep running | kept                  | kept       |
| server crash, `phux kill --server`, reboot   | end          | come back             | lost, unless [`restore.scrollback`](#kept-scrollback) |

### Before a reboot

Run `phux doctor --reboot` **before** stopping the server. Unlike `phux restore
--dry-run`, it includes running local panes. It checks service supervision,
automatic startup and the server's relaunch policy. It never starts a process
in a pane. `--json` gives a verdict, resource keys, live pane ids, actions and
issues without printing the commands or conversation ids. Exit 1 means the
check could not verify recovery or something needs attention.

A shell returning does not save the build, editor or agent you launched in it.
Finish that work or save a checkpoint first. A fresh agent is not a resumed
conversation. A refused command needs review, not a blanket approval. Run the
check again after changes. An older server without a plan cannot give a pass.

This is a snapshot of local recipes, not a guarantee. It cannot check unsaved
buffers, background jobs, credentials, external session files, remote hosts or
whether the machine will be reachable. Arrange disk unlock and login access
before rebooting a remote machine (especially a Mac with FileVault).

### After a restart

When the server stops, its programs stop. The next server brings back
sessions, tabs, panes, and each pane's directory, and starts every pane
again in every session, as `phux restore` would. With
[`restore.on-start`](./reference/config.md) set to `false` they come back
with nothing running until you ask:

```sh
phux restore       # start every pane a server stop ended; resumes supported agents
phux relaunch @4   # start one pane again
phux rm @4         # forget it instead
```

`phux restore` never replays an agent's one-shot task, and never types into
a program. It starts your default shell, another shell listed in
`/etc/shells` that a pane was started as, enabled agent integrations, a
trusted OSC 7577 resume, and legacy `[[restore.program]]` resumes. Any other
saved command is refused, and nothing runs, until you review its exact recipe
and type yes: `phux relaunch ^KEY --approve-raw`, with the key `phux restore`
prints ([why](./organization.md#restore-and-executable-authority)). To also
resume programs that report
[OSC 7577](./program-protocol.md#program-resume-osc-7577) (or, for older
programs, a legacy resume token):

```toml
[restore]
program-resume = true

[[restore.trust]]
command = "nvim"

[[restore.program]]
app = "nvim"
command = ["nvim", "-S", "${PHUX_RESUME_TOKEN}"]
```

`program-resume` is off unless you turn it on. `[[restore.trust]]` lists the
programs a verified OSC 7577 report may start; nothing is listed for you.
`phux restore --dry-run` prints each escaped command before anything runs.
The legacy `[[restore.program]]` entry is only for OSC 7501 `resume=`.

`phux service install` runs the server under launchd or systemd (with
linger on Linux), so it starts at login and after a reboot.

### Kept scrollback

```toml
[restore]
scrollback = 2000                        # lines per pane, at most 10000; 0 is off
scrollback-exclude = ["secrets", "psql"] # session, pane, or program names
```

A pane that starts again then has its last lines in its history, above a
`-- before the restart, … --` divider. A crash loses the last few seconds of
output, and only the main screen is kept, never a full-screen program's.
Read [what is on disk](./security.md#kept-scrollback) before turning it on.
Restart the server after changing it.

## Agents

phux tracks which panes run a coding agent and its state: `working`,
`blocked` (waiting for you), `idle`, `done`, or `unknown`. The sidebar and
<kbd>C-a</kbd> <kbd>q</kbd> use it. See [Coding agents](./agents.md).
