---
group: start
order: 2
nav: Your first session
---

# Your first session

Start something in a terminal, close the terminal, and come back to find it
still running. It takes about two minutes.

![A clock runs in a session called demo. You detach and get your own prompt back. When you attach again, the clock has kept going.](./assets/detach.svg)

## In a terminal

[Install phux](./install.md) if you haven't, then open a terminal and run:

```sh
phux new demo
```

You get an ordinary shell with a sidebar and a status bar. Give it something
to do:

```sh
while sleep 1; do date; done
```

## Detach and come back

Press <kbd>Ctrl+A</kbd>, let go, then press <kbd>d</kbd>. You're back where you
started, and phux tells you how to return:

```text
phux: detached from demo, still running; come back with `phux attach demo`
```

Close the whole terminal if you like. Then open a new one and run:

```sh
phux attach demo
```

The clock never stopped. A build, a dev server or a coding agent would have
kept going too.

## The prefix

Every phux key starts with <kbd>Ctrl+A</kbd>, written `C-a`. These five are
enough for the first day:

- `C-a %` splits the pane side by side. `C-a "` splits it top and bottom.
- `C-a o` moves to the next pane.
- `C-a c` opens a new tab.
- `C-a d` detaches.
- `C-a Space` searches every command, so you can forget the other four.

Press `C-a` and wait a moment, and phux shows you what can come next.

## If it didn't work

- **`phux: command not found`**: open a new terminal so it picks up the install.
- **`demo` is already taken**: pick another name, or run `phux attach demo`.
- **The clock is gone**: a restart of the computer, or of the phux server, ends
  running programs. [What survives what](./concepts.md#what-survives-what).
- **Something else**: run `phux doctor`. It says what is wrong and how to fix it.

Done playing? `phux kill demo` ends the session. It asks first.

## In the desktop app

The [desktop app](./install.md#desktop-app) shows the same sessions, `demo`
included. Press <kbd>⌘K</kbd> on macOS or <kbd>Ctrl+Shift+K</kbd> on Linux to
search every command. Quit the app whenever you like; your programs keep
running. [The app's keys](./blood-desktop.md#ten-keys).

## Coming from tmux

You already know most of this. Use `C-a` where you used `C-b`, and
[bring your own keys](./config.md#coming-from-another-multiplexer) if you'd
rather not relearn them.

<a id="scroll-and-copy"></a>

To scroll back and copy, press `C-a [`. The
[copy mode keys](./keys.md#copy-mode-keys) will feel familiar.

For tmux's `prefix q`, press `C-a i`: every pane shows its number, and a digit
takes you there. In the desktop app it is Cmd+' on Mac and Ctrl+Shift+' on Linux.

<a id="run-an-agent"></a>

## Next

Put a coding agent in there: [pick your agent](./agents.md).
