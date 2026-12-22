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
  program exits, unless `[defaults] retain-on-exit = true`: then it stays in
  its layout with its last screen, and Rune or `phux attach` closes it on
  Return or a click.
- A **tab** holds panes, split side by side or stacked. `api:0` selects
  tab 0 in `api`. The action `new-tab` also accepts the tmux spelling
  `new-window`.
- A **session** is a named set of tabs, usually one per project. A session
  you create stays, empty, until you end it (`phux kill`). The session bare
  `phux` starts, and one from `phux new --ephemeral`, ends with its last
  program.

`phux lock api:0` blocks tab closure until `phux unlock api:0`.
Killing the session still closes its locked tabs.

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
panes letterboxed or cropped instead of resizing them. A letterboxed pane in
the terminal UI names the client that sized it, such as "Sized by
phux-rune's phone"; Lock view size takes the size back.

## Hosts

A host is another machine running its own server that this machine knows
how to reach. No account or hosted service sits in between.

```sh
phux host add me@mini   # once, over SSH
phux attach mini
phux ls --all           # sessions here and on every host
```

## Targets

A target names what a command acts on. `phux help targets` prints the full
grammar (tabs, tags, agents, keys, linked machines); for example:

| Target | Means | Example |
| --- | --- | --- |
| `name:G.P` | pane `P` of tab `G` (numbers from 0) | `phux send-keys work:1.0 C-c` |
| `name:label` | a uniquely labeled pane in a session | `phux snapshot work:tests` |
| `@N` | a pane by id | `phux run @7 'cargo test'` |
| `%name` | the pane a named agent runs in | `phux snapshot %reviewer` |
| `#tag` | every pane carrying a tag | `phux kill #build` |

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
  session or pane. `phux relaunch` or `phux restore` starts a new run in the
  same pane: same key, new process.

## Which pane is yours

A command run in a pane acts for that pane: mail and claims are signed with
it, and `phux notify`, `phux resource show` or a spawn use it by default.
`PHUX_TERMINAL_ID` only says which pane that is meant to be. Everything the
pane starts inherits it, including a service that later leaves the pane, so
phux checks: the pane's own process must be an ancestor of the command, or
lead its session. `phux whoami` shows the result.

| Where the command runs | Its pane |
| --- | --- |
| The pane's shell, an agent there, its tools, hooks and MCP servers | confirmed |
| A background job (`&`, `nohup`) of the pane's own shell, even once its parent exits | confirmed while the pane's first process runs |
| A background job of an agent's shell tool, once that tool's shell exits | not its pane |
| `setsid` or `sudo` with its parent still running | confirmed |
| tmux, while a tmux client in the pane shows it | confirmed |
| A daemon (its own session, parent gone), a detached tmux, most other multiplexers | not its pane |
| A Linux sandbox or container with its own process ids | what the server says |
| Any of these while the server does not answer | unknown |

phux says why when the pane is not confirmed.

- **Not its pane:** it is not used. A message is signed `$USER`. Reading or
  taking mail and claiming paths are refused, since those are a person's, and
  a command that needs a target asks for one.
- **Unknown:** nothing is done as anybody else. A message is sent as the pane,
  with a warning; claims and anything that reads or changes mail fail with
  `caller_unknown` (exit 4) and change nothing. Retry, or name yourself.

Codex and Claude Code can run shell commands in a sandbox that hides the
pane's processes. The server still sees the command, and confirms it. When it
cannot (it is older than this check, or tmux is in between), the pane is
trusted, and the doubt is printed and shown as `pane_doubt`.

To speak as a pane or a name anyway, pass `--as` or set
`PHUX_AGENT_ADDRESS`; to act on a pane, name it (`@7`). An agent's background
job needs this: `--as "@$PHUX_TERMINAL_ID"`. In a
[hook](./hooks.md), the variable is the pane the event is about: commands act
on it by default, but do not speak as it.

This catches mistakes, not misuse: any program running as you can name any
pane. It also cannot tell apart programs in one pane. A service that runs many
agents and is still a child of the pane speaks as that pane for all of them;
give each its own `PHUX_AGENT_ADDRESS`.

## What survives what

| Event | Programs | Sessions, tabs, panes | Scrollback |
| --- | --- | --- | --- |
| detach, close the terminal, lose SSH, client crash | keep running | kept | kept |
| `phux update` or `phux upgrade` | keep running | kept | kept |
| `phux server restart`, server crash, `phux kill --server`, reboot | end | restored on startup | lost, unless [`restore.scrollback`](#kept-scrollback) |

### Before a reboot

Run `phux doctor --reboot` **before** stopping the server. Unlike
`phux restore --dry-run`, it includes running local panes. It checks service
supervision, automatic startup and the server's relaunch policy, and never
starts a process in a pane. `--json` gives a verdict, resource keys, live
pane ids, actions and issues without printing the commands or conversation
ids. Exit 1 means the check could not verify recovery or something needs
attention.

Save buffers, finish jobs and checkpoint agent conversations: a fresh shell
cannot recover a running job. Review refused commands individually and rerun
the check after changes. Without a valid server plan, the check fails.

The check covers local launch recipes. Verify credentials, external session
files and remote access separately. Before rebooting a remote machine,
arrange disk unlock and login access, especially on a Mac with FileVault.

### After a restart

The next server restores sessions, tabs, panes and working directories.
By default it relaunches programs under the rules below. With
[`restore.on-start`](./reference/config.md) off, a reboot leaves panes
stopped, but `phux server restart` still runs `phux restore`. For stopped panes:

```sh
phux restore       # relaunch eligible panes in all sessions
phux relaunch @4   # start one pane again
phux rm @4         # forget it instead
```

`phux restore` never replays an agent's one-shot task, and never types into
a program. It starts your default shell, another shell listed in
`/etc/shells` that a pane was started as, enabled agent integrations, a
trusted OSC 7577 resume, and legacy `[[restore.program]]` resumes. Any other
saved command is refused until you review its exact recipe and type yes:
`phux relaunch ^KEY --approve-raw`, with the key `phux restore`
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
Run `phux upgrade` to apply the change without closing panes.

## Agents

phux tracks which panes run a coding agent and its state: `working`,
`blocked` (waiting for you), `idle`, `done`, or `unknown`. The sidebar and
<kbd>C-a</kbd> <kbd>q</kbd> use it. See [Coding agents](./agents.md).
