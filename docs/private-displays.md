---
group: build
order: 7
---

# Desktop apps, and your screen

A program with windows can be a tile. You type and click in it as in any other,
from every device that shows the session.

```sh
phux spawn --app gedit -- notes.txt   # one program
phux spawn --display -- cargo run     # Linux: a terminal, and beside it a screen for what it starts
phux spawn --window screen            # what is on the screen of that computer already
phux spawn --window Notes             # Mac: one window that is open already
```

On Linux a program that phux opens runs on a screen of its own that nobody sits
at, so nothing opens on yours. With `--display`, whatever the command or shell
starts opens on the screen beside it, which goes with the terminal. The computer
that runs phux's server needs `sway`. X11 programs also need `xwayland`, and
`phux agent tree` needs `at-spi2-core`.

A Mac has no such screens. The program opens on yours, always as another
instance, and the tile shows its front window.

## Use it from a script or an agent

The commands are those of [web pages](./resource-kinds.md#read-and-use-a-page):

```sh
phux agent tree snapshot @7                      # its controls and text
phux agent tree click @7 --name Save
phux agent page type @7 "hello"
phux agent page key @7 Control+s                 # on a Mac Meta+s
phux agent surface snapshot @7 --out window.png
```

Places are in pixels of the picture, from its top left corner. `copy` says what
was marked or copied last. Not every program says what is only marked, and no
Mac does, so press the key to copy first. A picture of more than 4 MiB comes at
half the width and height, and places are those of that picture.

A program that does not say what it shows has an empty tree; use the picture
then. Chromium and Electron programs say what is in a page only when they are
started with `--force-renderer-accessibility`.

## Your own screen

With several screens, name one: `--window screen:DP-1`, or on a Mac
`--window screen:2`. A window of a Mac is a program, or a program and a part of
the title: `--window Notes:Shopping`. While somebody uses it this way, a
notification on that computer says so. Closing the tile leaves it as it is.

On Linux this needs a compositor that lets programs take pictures and type, such
as sway or Hyprland (`wlr-screencopy`). GNOME and KDE do not, and the tile says
so. A picture of one window would show what lies over it, so Linux has whole
screens only.

On a Mac, phux Server needs two
[permissions](./install-options.md#macos-permissions): Screen Recording to show
a window, and Accessibility to type, click and read its tree. macOS asks when
you open the first one, and not before.

A key that is typed there is let go at once, so holding one down does nothing
more, and a button that is held is let go when nobody looks any more. The tile
ends when its monitor is unplugged.

This reaches past what phux started. Another person needs a share that names
`display` for a screen, or `window` for a window or a program on a Mac. A share
of the session is not enough. Reading what you copied takes the right to type
there, because it need not have been on the screen.

## A separate screen, not a sandbox

What runs in a tile is yours: it reads and writes your files and uses your
network, like a program in a terminal. On Linux, opening one, watching it and
typing in it take the same rights as a terminal.

There it is kept away from your own screen. It is not told of your Wayland or
X11 display, and has a session bus of its own, so it does not find your
clipboard, your desktop's file dialogs, or a copy of itself that you have open
already. Your login keyring is not there either.

## When it ends

The tile ends when the program has ended and its last window is closed. Closing
the tile ends the program. A program that detaches itself on purpose, as a
service does, may go on, as it does after a terminal.

On Linux, `phux upgrade` leaves it running. Stopping the server ends it.
