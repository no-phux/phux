# phux's changes to Blood's window kit

`bun tools/main.ts desk` applies these patches to Blood's `ui` packages at the pinned commit. They are
phux's own; none has been offered to Blood.

What can be written beside `ui` is in [`../native`](../native), where a new Blood cannot conflict with
it (`AppHost`): the menu bar of the Mac, opened links, files and folders, and Services; notifications and file
dialogs on the Mac and Linux. A patch is for what only `ui` can do, and keeps its code in new files where it
can.

## With each new pin

```sh
bun tools/main.ts desk-patches COMMIT   # do they still apply? needs no compiler
bun tools/main.ts desk check            # do the patched packages compile?
```

## The patches

| Patch | What a program gets |
| --- | --- |
| mouse buttons (4) | Right, middle, back and forward, pressed, dragged and released; also for programs in a terminal |
| scroll sideways | Linux: both axes, and the phases of a touchpad |
| drops | `Window.accept_drops`, `EV_DROP`, `Window.take_drop`: files, links and text from other apps |
| chords | `Window.app_chords`: Ctrl+Q, F11 and Ctrl+Super+F reach the app on Linux |
| Wayland input methods | `EV_PREEDIT` and `EV_COMMIT` through text-input-v3 |
| terminal's text | macOS screen readers: every row, the focus on the terminal, no groups without a name |
| X11 input methods | The same two events through XIM, for the input method in `XMODIFIERS`; needs `libxcb-imdkit` |
| terminal by points | `PaneState.scroll_by(points, now)` in `ui.terminal`, for the scrollback; stops between two rows |
| a terminal's overlays | `PaneState.own_overlays`: the app draws the find bar and the paste question itself |
| words in a terminal | two clicks select a whole path, flag or version, also over a wrapped line; `:`, quotes and brackets end it |
| the time of a click | The time the person pressed, not when the app read it, so that a double click stays one while the app is busy |
| wakes without a frame | `Shell.wake_fd` and `Shell.wake_at` end the wait of `Runner.next`; nothing is sent or drawn |
| drops through `Runner` | `Runner.next_drop` after each turn, `Runner.post_drop` in scripts |
| screen readers on Linux | A window's tree on the accessibility bus (AT-SPI), where D-Bus's headers are at build time |
| `Cmds.unseen` | A message that changed nothing to be seen, such as a key for a program, causes no frame |
| only one graphics driver | Linux starts Vulkan alone, which takes less memory and time; a Wayland window falls back to OpenGL |
| a picture on the clipboard | `blood_linux_clipboard_read_png`: a copied picture as a PNG on X11 and Wayland; text programs get text as before |
| fonts of a terminal | `Window.font` takes `ui.FONT_SLANTED` with a weight, and `monospace` for the system's own font of one width |
| letters apart | Linux: a font with letters of one width joins no "fi", which would take one cell instead of two |
| chords | Linux: Ctrl+Shift+comma is the key of the comma, as on a Mac, and not "<" |
| Option as Alt | macOS: `blood_ui_set_option_is_alt` names the Option keys that type no letter while an input method is on |
| pipelines at first use | Linux makes the GPU pipelines for triangles, strokes, images and cut-outs when one is drawn |
| input methods on Wayland | The place of the cursor is sent when it moved, not on each turn, which lost what was typed; Escape ends the composed text |
| letters of any script | Linux: what neither the font nor DejaVu Sans has comes from an installed font that has it (Blood #2861) |
| emoji and marks | Emoji have their colours on Linux, joined ones and flags too; Hindi, Arabic and Thai letters join and carry their marks; a letter that no font has is a box |
| monospace is measured | The cells of a pane on Linux are as wide as the letters when no font is chosen |
| a small atlas | A new window on Linux takes 4 MB less, since the empty rows of its glyph picture are neither written nor sent |
| start beside the display | The graphics driver and the fonts are loaded on Linux while the window is made, so the first picture comes about 60 ms sooner |
| fractional scale | Letters are sharp on a Wayland screen at 1.25 or 1.5, which was drawn at 2 and shrunk (from Blood's issue 175) |
| the scale of X11 | A window on X11 has the size that the person chose for the screen (Blood's own #4670; goes when they merge it) |
| lines on pixels, closed corners | The lines of boxes in a terminal are equally thick everywhere, at any scale of the screen |
| the primary selection | `blood_linux_primary_read` and `_write`: what was selected last, for a middle click, on X11 and Wayland. Goes when Blood #4739 brings its own |
| no frames for nobody | A window that is minimised, on X11 or a Mac, draws nothing until it can be seen again |
| keys of every program | `Window.register_hotkey` works on X11 too, so a key opens the quick terminal whatever is in front; its window has no title bar there, and keeps the keyboard on Wayland |
| the keyboard after closing | On a Mac the next window takes the keyboard when the one in front closes |
| Insert and the keypad | On Linux Insert and the arrows of the keypad reach the app |
| the reason for no window | On Linux only a missing display is said to be one, not a missing driver or font |
| the end of the app | Cmd+Q, Quit in the Dock and a log out reach `on_quit`, and are not the closing of a window |
| waits on time | On a Mac a short wait ends on time, and not 60 ms late, while a window is in front |
| accessibility as text | `Runner.access_text(window)`: the tree a screen reader gets, for tests and `--tree` |

The generated Wayland bindings in 0008 keep the notice of `text-input-unstable-v3` (Intel, Jan Arne Petersen,
Red Hat, Purism): not MIT, and a package must contain it.

## To change one

Commit on a checkout of Blood at the pin, one commit a patch, and write them again:

```sh
git format-patch --no-signature --zero-commit --no-stat -N --full-index -o DIRECTORY PIN
```

`probe` is a window that prints each event it gets. `probe/mac.sh` uses it on a Mac as a person does; the
workflow `desk-ui-proof` runs that.

## Still missing

- Drops: on Windows, and X11 sources that send in pieces (INCR).
- Releases of keys on Linux, which the kitty keyboard protocol can report.
- Linux: `ui.desktop` is a stub: use `AppHost` for notices and dialogs. Nothing stores credentials.
