---
group: build
order: 7
---

# Programs with windows

On Linux, a program with windows can be a tile. It runs on a screen of its own
that nobody sits at, so nothing opens on yours. You type and click in the tile
as in any other, from every device that shows the session.

```sh
phux spawn --app gedit -- notes.txt   # one program
phux spawn --display -- cargo run     # a terminal, and beside it a screen for what it starts
```

With `--display`, whatever the command or shell starts opens on the screen
beside it. The screen goes with the terminal.

The computer that runs phux's server needs `sway`. X11 programs also need
`xwayland`, and `phux agent tree` needs `at-spi2-core`.

## Use it from a script or an agent

The commands are those of [web pages](./resource-kinds.md#read-and-use-a-page):

```sh
phux agent tree snapshot @7                      # its controls and text
phux agent tree click @7 --name Save
phux agent page type @7 "hello"
phux agent surface snapshot @7 --out window.png
```

Places are in pixels of the picture, from its top left corner. A program that
does not say what it shows has an empty tree; use the picture then.

## A separate screen, not a sandbox

What runs there is yours: it reads and writes your files and uses your network,
like a program in a terminal. Opening one, watching it and typing in it take the
same rights as a terminal.

It is kept away from your own screen. It is not told of your Wayland or X11
display, and has a session bus of its own, so it does not find your clipboard,
your desktop's file dialogs, or a copy of itself that you have open already.
Your login keyring is not there either.

## When it ends

The tile ends when the program has ended and its last window is closed. Closing
the tile ends the program. A program that detaches itself on purpose, as a
service does, may go on, as it does after a terminal.

`phux upgrade` leaves it running. Stopping the server ends it.
