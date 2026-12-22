---
group: start
order: 4
nav: Compare tools
---

# Compare terminal and agent workflows

Try a familiar task in phux while your existing workspace keeps running.

## At a glance

| If you use… | Try this in phux |
| --- | --- |
| tmux sessions and splits | Create a session with `phux new work`, then use [tabs and panes](./getting-started.md#the-prefix). |
| Zellij layouts | Describe the commands and splits in a [project recipe](./projects.md). Review the commands before trusting it. |
| Ghostty as your terminal | Run `phux` inside it. Import a [theme](./themes.md) separately from key bindings. |
| Rex Lua configuration | Point phux at your [init.lua](./lua.md#point-phux-at-the-file) and inspect `phux lua keymap`. |
| Herdr workspaces or cmux tabs | Organize sessions by [project](./projects.md#grouping-sessions) and inspect agent state with `phux agent list`. |
| One's agent inbox on your phone | [Pair the phone](./clients.md#phones) with the computer that runs your agents. Their questions arrive in the Inbox; phux has no account or telemetry ([privacy](./privacy.md)). |
| OpenCode (Rune) | Use the [phux plugin](../integrations/opencode-rune/README.md) to see agents in the OpenCode app. The phux [desktop app](./clients.md#desktop) is a separate client for phux sessions. |

## Choose by the job

- **A shell on a remote machine:** start with [SSH](./ssh.md#attaching-over-ssh).
- **Repeated access from a laptop and phone:** [pair each device](./remote.md)
  with the server that owns the shell.
- **Automation:** read a specific pane with `phux snapshot @7` (replace `@7`
  with an ID from `phux ls -l`).

[Preview your bindings](./config.md#coming-from-another-multiplexer) and
recreate one layout. Key migration does not transfer live processes.

## What survives what

Detaching a phux client keeps programs running on the server. A reboot
ends those processes. Before relying on automatic recovery, run
`phux doctor --reboot` and review [what phux can restart](./concepts.md#before-a-reboot).

## Measurements

On September 30, 2026, a loaded M4 Pro ran phux 0.46, tmux 3.7c and Herdr
0.9.0. The median key echo ranking reversed between
[run 1](https://phux.sh/benchmarks/2026-09-30/run1/samples.json) and
[run 2](https://phux.sh/benchmarks/2026-09-30/run2/samples.json).
The tmux server used the least memory in both.

Key echo measures terminal bytes. It excludes screen rendering, and server
memory excludes the client. These results apply to the versions tested.
