---
group: start
order: 2
nav: Quickstart
---

# Getting started

Split a session into two panes, detach, then come back to the same two shells.

![Two panes in the demo session. Detaching reveals the local prompt. Reattaching shows the same two process IDs.](./assets/detach.svg)

## In a terminal

[Install phux](./install.md), then open a terminal outside phux.
If you're using the desktop app, [start there](#in-the-desktop-app).

```sh
phux new demo
```

If `demo` already exists, use a new name throughout this exercise.

## The prefix

Press **Ctrl+A**, release both keys, then press **%**. You now have two panes
side by side. In the new shell, print its PID:

```sh
printf 'shell pid: %s\n' "$$"
```

`C-a` means Ctrl+A. Pause after it to see the [available keys](./reference/keys.md)
or press Space to open the command palette.

## Detach and come back

Press `C-a d`. Back in the original terminal, run:

```sh
phux ls
phux attach demo
```

Repeat the `printf` in the same pane. The PID should match.
`exit` ends a shell. [Restarting the server](./concepts.md#what-survives-what)
ends running jobs.

To finish, detach again. If you created `demo` and are done with it,
`phux kill demo` asks before ending the session. Use `phux detach demo` only
to disconnect **every** client viewing `demo`; omitting the name disconnects
all clients on the server.

## In the desktop app

Open [the desktop app](./install.md#desktop-app) on the same host.
Select an existing session or create one. Open the command palette
(<kbd>⌘K</kbd> on macOS, <kbd>Ctrl+Shift+K</kbd> on Linux) and choose **Split right**.
Quit and reopen the app to see both shells again.

[Desktop shortcuts](./reference/app-keys.md) · [Pair a phone](./clients.md#phones)

## Run an agent

[Set up your agent](./agents.md#agent-setup), then start it in one pane and
run `phux agent list` in another. In the terminal UI, `C-a q` jumps to an agent that needs you
and `C-a Q` returns. [Coordinate two agents](./agent-quickstart.md).

## Scroll and copy

Press `C-a [` to enter copy mode. Search with `/`, type a term and press
Enter. Press `v` to start selecting, move with the arrows, then press `y`
to copy. Over SSH, your terminal must allow OSC 52 for clipboard access.
See [copy mode keys](./keys.md#copy-mode-keys).

## Coming from tmux

Use `C-a` in place of `C-b`. `tmux new-window` becomes `C-a c`; `C-a i`
shows pane numbers; `C-a q` jumps to a pane that needs attention. Preview
[tmux or Zellij key migration](./config.md#coming-from-another-multiplexer)
before changing your bindings.

## Next

Save a [project layout](./projects.md), [attach over SSH](./ssh.md#attaching-over-ssh),
or [script a pane](./scripting.md).
