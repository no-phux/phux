---
group: start
order: 4
---

# phux vs tmux, Herdr, cmux, and OpenCode (Rune)

How phux differs from four tools that also keep terminal or agent work
running and can be scripted or extended. Facts about tmux, Herdr and cmux
were checked against their own docs on 2026-10-19 (tmux 3.8, Herdr 0.9.5,
cmux 0.65.2). Facts about OpenCode (Rune) were checked against
[its repository](https://github.com/anomalyco/opencode-rune) on 2026-12-04
(dev build 0.0.0-dev-533; [dev is its only channel](https://github.com/anomalyco/opencode-rune/blob/dev/docs/releasing.md#channels)).

OpenCode (Rune) is the OpenCode desktop app rewritten in Rust on
[Rune](https://github.com/anomalyco/rune), the framework
[Phux Rune](../clients/rune/README.md), phux's desktop app, is also built
on. They are separate apps.

## At a glance

|                     | tmux                    | Herdr                           | cmux                                 | OpenCode (Rune)                       | phux                                    |
| ------------------- | ----------------------- | ------------------------------- | ------------------------------------ | ------------------------------------- | --------------------------------------- |
| What it is          | terminal multiplexer    | workspace app for coding agents | native Mac terminal app              | desktop client for OpenCode sessions  | terminal multiplexer with a scriptable server |
| Programs live in    | a background server     | a background server             | the app, unless you opt in to a tmux owner | the OpenCode server, a [background service](https://github.com/anomalyco/opencode-rune/blob/dev/docs/trying-opencode-rune.md#1-install-the-dev-build) | a background server |
| Clients             | one terminal client     | one terminal client             | the Mac app                          | the app on macOS, Windows, Linux, and in a browser | terminal UI, desktop app, phones (testing), scripts |
| Agent state         | add it yourself         | yes, mostly from the screen     | notifications                        | OpenCode's own, from the [server's events](https://github.com/anomalyco/opencode-rune/blob/dev/crates/opencode-kit/README.md) | yes, best evidence first ([states](./agents.md#agent-states)) |
| Scripting           | commands, [control mode](https://github.com/tmux/tmux/wiki/Control-Mode) | [socket API](https://herdr.dev/docs/socket-api/) | [CLI and socket API](https://cmux.com/docs/api) | [JS plugins](https://github.com/anomalyco/opencode-rune/blob/dev/crates/opencode-plugin-spec/docs/writing-a-plugin.md), reloaded on save | [JSON CLI](./scripting.md), MCP, [protocol](./protocol.md) |
| Other machines      | run tmux there over SSH | SSH, a server on each machine   | `cmux ssh`                           | [several OpenCode servers](https://github.com/anomalyco/opencode-rune/blob/dev/ARCHITECTURE.md#tier-3-crates), some over [SSH](https://github.com/anomalyco/opencode-rune/blob/dev/plugins/ssh/plugin.toml); [QR pairing](https://github.com/anomalyco/opencode-rune/blob/dev/plugins/pairing/plugin.toml) | `phux host add`, then attach directly   |

OpenCode (Rune) has one harness by design: its
[AGENTS.md](https://github.com/anomalyco/opencode-rune/blob/dev/AGENTS.md#official-app)
makes the official OpenCode app the reference for behaviour. Its terminals
are [Ghostty-VT tabs](https://github.com/anomalyco/opencode-rune/blob/dev/crates/terminal/README.md)
over the server's `/api/pty` WebSocket, beside the session timeline. It is
MIT-licensed, and other Rune apps can
[embed its crates](https://github.com/anomalyco/opencode-rune/blob/dev/README.md#architecture)
(the session timeline, the terminal pane, the OpenCode client) by git
dependency. Phux Rune does this behind a lab: the shipping desktop and phone
graphs link `opencode-view`, which draws an existing OpenCode session's
[timeline in a pane](../clients/rune/OPENCODE.md) beside your terminals, and
phux ships a [plugin](../integrations/opencode-rune/README.md) that shows
phux agents inside OpenCode (Rune).

## Choose by the job

| Main job                                                        | Pick  | Trade-off                                              |
| --------------------------------------------------------------- | ----- | ------------------------------------------------------ |
| shells that survive SSH, with keys everyone knows               | tmux  | agent awareness is yours to add                        |
| one cohesive workspace for many coding agents                   | Herdr | you adopt its workspace model and client               |
| a native Mac terminal with a built-in browser and notifications | cmux  | quitting the app ends programs unless you opt in to its tmux owner |
| OpenCode sessions in a native app, on any desktop OS or a browser | OpenCode (Rune) | one harness; terminals are a session's tabs, not the unit of work; dev builds only |
| several clients on the same panes, scripting, other machines    | phux  | more moving parts, far less history than tmux          |

[Coming from tmux](./getting-started.md#coming-from-tmux) lists the key
differences.

## What survives what

|                 | Client detaches or closes | Server or app restarts |
| --------------- | ------------------------- | ---------------------- |
| tmux            | programs run on           | everything gone        |
| Herdr           | programs run on           | layout, new shells; [some agents resume](https://herdr.dev/docs/session-state/) |
| cmux            | quitting ends them, unless the [tmux owner](https://github.com/manaflow-ai/cmux/blob/main/docs/local-tmux.md) holds them | layout, directories, some scrollback, new shells; [some agents resume](https://github.com/manaflow-ai/cmux#session-restore) |
| OpenCode (Rune) | not documented; terminals run on the OpenCode server, a background service [shared with the CLI](https://github.com/anomalyco/opencode-rune/blob/dev/docs/trying-opencode-rune.md#1-install-the-dev-build) | not documented for terminals; a service replaced on a version change [hands them over](https://github.com/anomalyco/opencode-rune/blob/dev/docs/trying-opencode-rune.md#1-install-the-dev-build); the app [restores](https://github.com/anomalyco/opencode-rune/blob/dev/ARCHITECTURE.md#tier-2-features) app windows, drafts and offline transcript copies |
| phux            | programs run on           | sessions, tabs, panes return, scrollback if you turn it on; programs don't ([details](./concepts.md#what-survives-what)) |

None of the five keeps programs running across a reboot.

## Measurements

On 2026-09-30, two runs compared the terminal clients of phux 0.46, tmux 3.7c, and Herdr 0.9.0 on one heavily loaded Apple M4 Pro. The rankings reversed between runs: phux's median key echo was the slowest of the three in one run and the fastest in the other. The one consistent result was that tmux's server used the least memory in both. Treat these as old versions on a noisy machine, not a speed ranking. The raw samples and commands are published for [run 1](https://phux.sh/benchmarks/2026-09-30/run1/samples.json) and [run 2](https://phux.sh/benchmarks/2026-09-30/run2/samples.json).

Key echo here is measured in terminal bytes, not from keystroke to pixel, and server memory isn't a whole application's footprint. Native apps such as cmux and OpenCode (Rune) need their own measurement.
