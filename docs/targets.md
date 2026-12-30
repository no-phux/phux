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
| `name:TAB` | a tab by its name | `phux kill work:logs` |
| `@N` | a pane by id | `phux run @7 'cargo test'` |
| `%name` | the pane or agent with this name | `phux snapshot %reviewer` |
| `self`, `starter` | the pane you type this in, and the one that opened it | `phux tag add self mine` |
| `left`, `right`, `above`, `below` | what is beside your pane | `phux snapshot right` |
| `^key` | a session, tab or pane by its key | `phux rename ^3fga2c logs` |
| `HOST/@N`, `HOST/work:logs` | the same on another computer in `phux host ls` | `phux snapshot box/@7` |
| `#tag` | every pane carrying a tag | `phux kill #build` |
| `phux://…` | a link to a pane, session or tab | `phux snapshot phux://pane/@7` |

A link is an address with a word before it: `phux://pane/` goes before
`@N` or `HOST/@N`, and `phux://session/` before `work` or
`work:logs`. The desktop app opens one. `phux pane link TARGET` prints the link to a
pane, and without a target the one to the pane you type it in. A tab has no number: one without a
name has its key.

`HOST/` works for the commands that take a target, and for the MCP tools. `phux cp` and `phux download` take `HOST:/path`. When a command names
two panes, both must be on one computer: a program goes on where it runs.
`phux launch`, `phux agent start`, `phux agent fork` and `phux play` use the
programs and files of the computer you run them on, and refuse a pane of a host
you added. So do `phux detach` and `phux restore`, which take the name of a session here.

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

Use `phux rename @N NAME` to name a pane. `%NAME` is that pane, and so is
`NAME` when no session is called that. If several panes share a name, use the
id of one.

## Names, ids, and keys

- A **name** (`work`, `work:logs`) is for people and can be renamed.
- A **pane id** (`@7`, `$PHUX_TERMINAL_ID` inside the pane) names a pane
  on one server for good. It survives a server restart, and no later pane there
  gets the number of one that is gone, unless an older phux ran in between.
  Another server, also a second one of yours on the same computer, counts for
  itself. Use ids in scripts.
- A pane's environment says it runs in phux: `TERM_PROGRAM=phux`,
  `TERM_PROGRAM_VERSION`, `PHUX_TERMINAL_ID` and `PHUX_SOCKET`. Variables
  naming the terminal the server was started from (`ITERM_SESSION_ID`,
  `LC_TERMINAL`, `KITTY_WINDOW_ID` and the like) are left out.
- A **key** (`^3fga2c`, shown by `phux ls -l`) is the lasting identity of a
  session, tab or pane. `phux relaunch` or `phux restore` starts a new run in the
  same pane: same key, new process.

## Panes and pages

`phux ls --json` lists every block, a terminal, an agent's conversation and a
web page alike ([more than terminals](./resource-kinds.md)). A page has a tree
of its controls and a picture. Read the tree where it covers the task.

## How long sessions and panes last

A pane closes when its program exits, unless `[defaults] retain-on-exit = true`:
then it stays in its layout with its last screen, and Rune or `phux attach`
closes it on Return or a click. A session you create stays, empty, until you end
it (`phux kill`). The session bare `phux` starts, and one from
`phux new --ephemeral`, ends with its last program. The action `new-tab` also accepts the tmux spelling `new-window`.

`phux lock api:logs` blocks tab closure until `phux unlock api:logs`.
Killing the session still closes its locked tabs.

`phux new NAME` refuses an existing name, even with `--ephemeral`.
`phux attach NAME` requires an existing session. With `defaults.attach-session`
set, an unnamed attach reuses the configured session or creates it once.
An older server that can't do this safely refuses the request.

`phux worktree open` likewise reuses the worktree's session or creates a
persistent one. A pane may still be starting when the command returns.
If the result is uncertain, check `phux ls` before trying again.
