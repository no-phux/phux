---
group: start
order: 2
nav: Quickstart
---

# Getting started

In the first minute, split a terminal, detach, and reconnect to the same
two shells. Start in a regular terminal outside phux. If you already have
the desktop app open, use the [desktop shortcuts](#in-the-desktop-app).

## In a terminal

[Install phux](./install.md) once with `brew install no-phux/tap/phux` or:

```sh
curl -fsSL https://phux.sh/install | sh
```

Open a fresh terminal if your shell can't find `phux`. Create a session:

```sh
phux new demo
```

If `demo` already exists, choose a fresh name throughout this exercise.
For everyday use, running `phux` alone starts a session on first use and
returns to your last session by default.

## The prefix

Press **Ctrl+A**, release both keys, then press **%**. You now have two
panes side by side. In the new shell, run:

```sh
printf 'shell pid: %s\n' "$$"
```

`C-a` below means Ctrl+A. Press it before **each** action:

- `C-a h` moves left; `C-a l` moves right. `C-a z` zooms the current pane.
  Repeat to see both panes again.
- `C-a "` splits below. `C-a c` opens a separate tab; `C-a p` goes back.
- `C-a Space` opens the command palette. Pause after `C-a` to see the
  [available keys](./reference/keys.md).

## Detach and come back

Press `C-a d`. Back in the original terminal, run:

```sh
phux ls
phux attach demo
```

Run the `printf` again in the same pane. The PID should match. The server
kept that shell running while you were away. `exit` ends a shell; detaching
leaves it running. See [what survives a restart](./concepts.md#what-survives-what).

To finish the exercise, detach again. If you created `demo` and have
finished all its work, `phux kill demo` asks before ending the session.
Use `phux detach demo` only if you intend to disconnect **every** client
viewing `demo`. Omitting the name disconnects clients across the server.

## In the desktop app

Open [the desktop app](./install.md#desktop-app) on the same host. Select `demo`
from the session switcher if you made it above. These shortcuts work
directly, without the terminal prefix:

| Action | macOS | Linux |
| --- | --- | --- |
| Switch or create a session | <kbd>⇧⌘S</kbd> | <kbd>Ctrl+Shift+S</kbd> |
| Split right | <kbd>⌘D</kbd> | <kbd>Ctrl+Shift+D</kbd> |
| Split below | <kbd>⇧⌘D</kbd> | <kbd>Ctrl+Shift+E</kbd> |
| New tab | <kbd>⌘T</kbd> | <kbd>Ctrl+Shift+T</kbd> |
| Command palette | <kbd>⌘K</kbd> | <kbd>Ctrl+Shift+K</kbd> |

Choose **Get started** in the palette to replay setup. See
[desktop shortcuts](./reference/app-keys.md) and [pair a phone](./clients.md#phones).

## Run an agent

Start an installed coding agent in one pane. Run `phux agent list` in
another. When the agent needs an answer, `C-a q` jumps to it and `C-a Q`
returns. See [agent setup](./agents.md#agent-setup) or
[coordinate two agents](./agent-quickstart.md).

## Scroll and copy

Press `C-a [` to enter copy mode. Search with `/`, type a term and press
Enter. Press `v` to start selecting, move with the arrows, then press `y`
to copy. Over SSH, your terminal must allow OSC 52 for clipboard access.
See [copy mode keys](./keys.md#copy-mode-keys).

## Coming from tmux

Use `C-a` in place of `C-b`. The equivalent of `tmux new-window` is `C-a c`.
`C-a i` shows pane numbers; `C-a q` jumps to a pane that needs attention.
Preview [tmux or Zellij key migration](./config.md#coming-from-another-multiplexer)
before changing your bindings.

## Next

Save a [project layout](./projects.md), [attach over SSH](./ssh.md#attaching-over-ssh),
or [script a pane](./scripting.md).
