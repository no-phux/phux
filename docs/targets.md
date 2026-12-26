---
group: automate
order: 1.2
nav: Name a session or pane
---

# Name a session or pane

Most commands need to know which session, tab or pane you mean. Look up the ways
to say it, and how long each name lasts.

## All target forms

A target names what a command acts on. `phux help targets` prints the full
grammar (tabs, tags, agents, keys, linked machines); for example:

| Target | Means | Example |
| --- | --- | --- |
| `name:G.P` | pane `P` of tab `G` (numbers from 0) | `phux send-keys work:1.0 C-c` |
| `name:label` | a uniquely labeled pane in a session | `phux snapshot work:tests` |
| `@N` | a pane by id | `phux run @7 'cargo test'` |
| `%name` | the pane a named agent runs in | `phux snapshot %reviewer` |
| `HOST/@N`, `HOST/work:1` | the same on another computer in `phux host ls` | `phux snapshot box/@7` |
| `#tag` | every pane carrying a tag | `phux kill #build` |
| `phux://…` | a link to a pane, session or tab | `phux snapshot phux://pane/@7` |

A link is an address with a word before it: `phux://pane/` goes before
`@N` or `HOST/@N`, and `phux://session/` before `work`, `work:1` or
`work:1.0`. `phux pane link` prints one, and the desktop app opens it. Tabs
count from 0 everywhere; only the older link `phux://tab/NAME/N`, still
read, counts them from 1.

`HOST/` works for the commands that take a target, and for the MCP tools. `phux cp` and `phux download` take `HOST:/path`. When a command names
two panes, both must be on one computer: a program goes on where it runs.
`phux launch`, `phux agent start`, `phux agent fork`, `phux play` and the
mirrors use the programs, files and screens of the computer you run them on, and
refuse a pane of a host you added. So do `phux detach`, `phux organize` and
`phux restore`, which take the name of a session here.

`HOST/@N` always means the pane on that computer. `HOST/work` can
also be the name of a session, tab or pane label on this computer, and then it
is that one, so:

- a command that shows or waits looks here first, and stops when the server
  here does not answer. When no server runs here, the name is the host's, also
  if a session of that name is stored here;
- a command that types, closes or changes something takes only `HOST/@N` from
  a host you added. `phux snapshot HOST/work --json` shows the number.

If a linked machine and a host you added have the same name, the linked one is
meant, and the command says so. While that linked machine is switched off, the
name is refused.

`phux attach` takes the same forms, and opens the session that holds the
pane or tab. A target that names nothing says which part of it is not there,
and the nearest name.

Use `phux rename @N LABEL` to label a pane. A unique label works on its
own, or with a session prefix. Existing session and tab names take
precedence. If several panes share a label, prefix it with the session name
or use an explicit pane id.

## Names, ids, and keys

- A **name** (`work`, `work:1`) is for people and can be renamed.
- A **pane id** (`@7`, `$PHUX_TERMINAL_ID` inside the pane) names a pane
  on one server for good. It survives a server restart, and no later pane there
  gets the number of one that is gone, unless an older phux ran in between.
  Another server, also a second one of yours on the same computer, counts for
  itself. Use ids in scripts.
- A pane's environment says it runs in phux: `TERM_PROGRAM=phux`,
  `TERM_PROGRAM_VERSION`, `PHUX_TERMINAL_ID` and `PHUX_SOCKET`. Variables
  naming the terminal the server was started from (`ITERM_SESSION_ID`,
  `LC_TERMINAL`, `KITTY_WINDOW_ID` and the like) are left out.
- A **key** (`^3f9a2c`, shown by `phux ls -l`) is the lasting identity of a
  session or pane. `phux relaunch` or `phux restore` starts a new run in the
  same pane: same key, new process.

## Panes, pages and displays

`phux ls --json` lists resources and their parents. A pane can also have
documents attached to it. For example, a browser **page** can publish both
an accessibility tree for reading controls and a pixel surface for seeing
the page. `observe@window` lets a client see individual app surfaces.
A mirrored **display** can expose every visible app on that screen.

Choose the narrowest view that covers the task. Permission to observe a
terminal does not grant access to a display. See [resource kinds](./resource-kinds.md)
and [mirror permissions](./security.md#pages-windows-and-displays).

## How long sessions and panes last

A pane closes when its program exits, unless `[defaults] retain-on-exit = true`:
then it stays in its layout with its last screen, and Rune or `phux attach`
closes it on Return or a click. A session you create stays, empty, until you end
it (`phux kill`). The session bare `phux` starts, and one from
`phux new --ephemeral`, ends with its last program. `api:0` selects tab 0 in
`api`; the action `new-tab` also accepts the tmux spelling `new-window`.

`phux lock api:0` blocks tab closure until `phux unlock api:0`.
Killing the session still closes its locked tabs.

`phux new NAME` refuses an existing name, even with `--ephemeral`.
`phux attach NAME` requires an existing session. With `defaults.attach-session`
set, an unnamed attach reuses the configured session or creates it once.
An older server that can't do this safely refuses the request.

`phux worktree open` likewise reuses the worktree's session or creates a
persistent one. A pane may still be starting when the command returns.
If the result is uncertain, check `phux ls` before trying again.
