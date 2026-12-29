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
phux spawn --window Safari:Docs       # a Mac: one window that is open there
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
`--window screen:2`. A notification on that computer says when somebody begins to
look, and while they use it. Closing the tile leaves the screen as it is.

On Linux this needs a compositor that lets programs take pictures and type, such
as sway or Hyprland (`wlr-screencopy`). GNOME and KDE do not, and the tile says
so. Only whole screens can be shown there, not one window that is open already.

On a Mac, phux Server needs two
[permissions](./install-options.md#macos-permissions): Screen Recording to show
a program or a screen, and Accessibility to type, click and read its tree. macOS asks when
you open the first one, and not before. Once you allowed it, open the
tile again; the server needs no restart for that. Later it may ask from time to time whether phux
may go on to see the screen, and until somebody answers there may be no picture.

A key that is typed there is let go at once, so holding one down does nothing
more, and a button that is held is let go when nobody looks any more. On Linux
the tile ends when its monitor is unplugged. On a Mac it waits for the screen to
come back.

A Mac films a screen or a window only while somebody looks, at up to 30 pictures a
second and only when something changed, and shows its own sign for that in the menu
bar and over the buttons of the window. The pointer is in the picture. A picture is at
most 2560 pixels long, so a denser screen comes smaller.

## One window that is open on a Mac

`--window PROGRAM` shows the front window of that program, and `--window
PROGRAM:TITLE` the front one of those with that in their title. Capital and small
letters are the same. The window has to be seen when you open the tile.

The tile stays with that window when its title changes, and shows a dialog that hangs
on it. What lies over it on the Mac is not in the picture. Its tree holds that window
and nothing else of the program. While it is minimized, hidden or on another space the
tile has no new picture.

What you type or click brings the window to the front on that Mac, as it would by hand.
If it does not come to the front, nothing is typed or clicked. Closing the tile leaves the
window open. Closing the window ends the tile, and phux does not open it again by
itself: what has that name later may be another window.

This reaches past what phux started. Another person needs a share that names
`display` for a screen, or `window` for a program or a window on a Mac. A share of the
session is not enough.

Whoever may only watch a program or a screen gets its picture. Reading what was
copied, or the tree, takes the right to type there: both can hold what the
picture does not show, such as a password that was pasted.

## A separate screen, not a sandbox

What runs in a tile is yours: it reads and writes your files and uses your
network, like a program in a terminal. On Linux, opening one, watching it and
typing in it take the same rights as a terminal. Linking a private screen to a
terminal with `--display` also takes `organize` on both blocks.

There it is kept away from your own screen. It is not told of your Wayland or
X11 display, and has a session bus of its own, so it does not find your
clipboard, your desktop's file dialogs, or a copy of itself that you have open
already. Your login keyring is not there either.

## When it ends

The tile ends when the program has ended and its last window is closed. Closing
the tile ends the program. A program that detaches itself on purpose, as a
service does, may go on, as it does after a terminal.

On Linux, `phux upgrade` leaves it running. Stopping the server ends it.
