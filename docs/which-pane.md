---
group: automate
order: 2.5
nav: Which pane is yours
---

# Which pane is yours

On the `next` channel; not in a numbered release yet.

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
| A sandbox: bubblewrap, Seatbelt, one with its own process ids | what the server says |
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
trusted, and the doubt is printed and shown as `pane_doubt`. The server
cannot when it runs in a container and the command does not, or when `/proc`
hides the processes of others (`hidepid`). Such a command does not count as
you ([below](#what-only-you-may-do)). If that happens to you, run the server
where it sees your processes.

The sandbox has to let the command open phux's socket (`$PHUX_SOCKET`). One
that does not makes every command fail with `transport`. phux puts no secret
into a pane's environment, so there is none to pass on.

To speak as a pane or a name anyway, pass `--as` or set
`PHUX_AGENT_ADDRESS`; to act on a pane, name it (`@7`). An agent's background
job needs this: `--as "@$PHUX_TERMINAL_ID"`. In a
[hook](./hooks.md), the variable is the pane the event is about: commands act
on it by default, but do not speak as it.

This catches mistakes, not misuse: any program running as you can name any
pane. It also cannot tell apart programs in one pane. A service that runs many
agents and is still a child of the pane speaks as that pane for all of them;
give each its own `PHUX_AGENT_ADDRESS`.

## What only you may do

The server takes four things from you alone, and not from a program in a
pane:

- to have a command run again that needs your yes (`phux relaunch`)
- to answer a question that is for a person
- to agree that a web page opens on your machine when a program asks for it
- to be given what a program in a pane copies

A program that leaves its pane (a daemon, a tmux of its own) is in no pane, as
you are at a terminal without phux. It does not count as you either: it still
has the `PHUX_TERMINAL_ID` and `PHUX_TERMINAL_SERVER` of that pane. phux
says so when it refuses. Start it from outside of phux, or say yes in another
client. If you give systemd the environment of a pane (`systemctl --user
import-environment`), all that it starts later looks as if it left that pane:
`systemctl --user unset-environment PHUX_TERMINAL_ID` ends that.

On a Mac, a few more count as you: a program that a pane started with `sudo` and
that goes on after its server crashed, some of the system's own programs once
they run in a session of their own, and what a [creator](./creators.md) starts
that you run yourself and not through phux.

The desktop app is yours also when you open it from a pane, with `open` on a Mac
or with `phux-blood`, `xdg-open` or `gio launch` on Linux.

What a page or another kind of tile runs is not you either, also after it left
that tile. phux gives `PHUX_CREATOR_SERVER` to each [creator](./creators.md)
that it starts, and all that one starts inherits it. A creator that you start
without `phux creator run` has to set it, to the path of phux's socket.

`phux approve` is not among them: you may type it in a pane, and so may any
program there.

This finds accidents and is no protection against a program that means to: one
that runs as you can drop the variables.
