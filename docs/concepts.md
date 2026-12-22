---
group: start
order: 3
nav: How phux works
---

# How phux works

phux keeps your programs running in the background, and shows them to you
wherever you happen to be. Five words cover the rest.

```text
your programs            what you look at them with

session "api"            a terminal
  tab ── pane, pane  ◀── the desktop app
  tab ── pane            your phone
session "web"            another agent
  tab ── pane
```

## Server

The server is the part you never see. It starts by itself the first time you run
`phux`, and it owns your programs. That's why closing a terminal doesn't end
them.

<a id="sessions-tabs-and-panes"></a>

## Sessions, tabs and panes

- A **pane** is one terminal, with one program in it.
- A **tab** is a screenful of panes, side by side or stacked.
- A **session** is a named set of tabs. Most people have one per project.

Try it. This makes a session called `api`, and the sidebar shows it:

```sh
phux new api
```

Press <kbd>Ctrl+A</kbd> then <kbd>%</kbd> for a second pane, and
<kbd>Ctrl+A</kbd> then <kbd>c</kbd> for a second tab.

## Clients

Whatever you look through is a client: `phux` in a terminal, the
[desktop app, your phone](./clients.md), or an agent using phux tools. You can
have several open on the same session. They all see the same thing, and typing in
one shows up in the others.

## What survives what

- **You close the terminal, lose the connection, or update phux**: nothing
  happens. Everything keeps running.
- **The computer restarts, or the phux server does**: your programs end. Your
  sessions, tabs and panes come back, without what was running in them.

[What to do after a restart](./recovery.md).

## Agents

phux also knows which panes hold a coding agent, and whether it's working or
waiting for you. That's the part most people come for.

## Hosts

Another computer running phux is a host. Add it once and its sessions sit next to
your own. Nothing goes through a company in the middle, and there is no account.
[From another machine](./remote.md).

## Next

[Pick your agent](./agents.md).

## Looking for something?

- <a id="targets"></a>[How to name a session, tab or pane in a command](./targets.md)
- <a id="names-ids-and-keys"></a>[Names, ids and keys](./targets.md#names-ids-and-keys)
- <a id="resources"></a>[Panes, pages and displays](./targets.md#panes-pages-and-displays)
- <a id="which-pane-is-yours"></a>[How phux knows which pane a command runs in](./agent-reference.md#which-pane-is-yours)
- <a id="before-a-reboot"></a>[Before a reboot](./recovery.md#before-a-reboot)
- <a id="after-a-restart"></a>[What starts again after a restart](./recovery.md#what-starts-again)
- <a id="kept-scrollback"></a>[Keep scrollback across a restart](./recovery.md#kept-scrollback)
- [Several screens on one session](./client-options.md#several-screens-at-once)
