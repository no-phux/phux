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

A patch goes when Blood's issue beside it is done, or when its code can live in the app or in `native`.

| Patch | What a program gets | Blood's issue |
| --- | --- | --- |
| 0001 | Linux: both axes, and the phases of a touchpad | #687 |
| 0002 | `Window.accept_drops`, `EV_DROP`, `Window.take_drop`: files, links and text from other apps. `Runner.next_drop` after each turn, `Runner.post_drop` in scripts | #166 |
| 0003 | Linux: Ctrl+Q and F11 reach the app (`Window.app_chords`), Ctrl+Shift+comma is the key of the comma, Insert and the arrows of the keypad arrive | #4339, #5569, #5571 |
| 0004 | macOS: `blood_ui_set_option_is_alt` names the Option keys that type no letter while an input method is on | #6239 |
| 0005 | The side buttons of a mouse, also for programs in a terminal | #3940 |
| 0006 | Wayland: `EV_PREEDIT` and `EV_COMMIT` through text-input-v3 | #174 |
| 0007 | Wayland: sharp letters at a scale of 1.25 or 1.5 | #175 |
| 0008 | X11: input methods (XIM), for the one in `XMODIFIERS` | #6233 |
| 0009 | `PaneState.scroll_by(points, now)`: the scrollback stops between two rows | #6236 |
| 0010 | `PaneState.own_overlays`: the app draws the find bar and the paste question | #6237 |
| 0011 | `Cmds.unseen`: a message that changed nothing to be seen causes no frame | #6238 |
| 0012 | Linux: letters that the font lacks come from an installed one; colour emoji; marks join their letters; no "fi" in one cell | #2861, #6234 |
| 0013 | The lines of boxes in a terminal are equally thick, and meet | #6235 |
| 0014 | Cmd+Q, Quit in the Dock and a log out reach `on_quit`, and are not the closing of a window | #4340 |
| 0015 | macOS: screen readers get every row of a terminal, and the focus on it | #6243 |
| 0016 | `Runner.access_text(window)`: the tree a screen reader gets, for tests and `--tree` | ours |
| 0017 | Two clicks in a terminal select a whole path, flag or version, also over a wrapped line | ours; moves to the app |
| 0018 | `Shell.wake_fd` and `Shell.wake_at` end the wait of `Runner.next`; nothing is sent or drawn | ours; moves to the app |
| 0019 | Linux: a window's tree on the accessibility bus (AT-SPI) | #173; moves to `native` |
| 0020 | Linux: `blood_linux_clipboard_read_png`, and what was selected last, for a middle click | #4802, #4739 |
| 0021 | X11: `Window.register_hotkey`. The window of the quick terminal has no title bar, and keeps the keyboard on Wayland | #165 |
| 0022 | `Window.font` takes `ui.FONT_SLANTED` with a weight, and `monospace` for the system's own font | #4436; moves to `native` |
| 0023 | macOS: a window that nobody sees draws nothing | #6241 |
| 0024 | macOS: the next window takes the keyboard when the one in front closes | #6240 |
| 0025 | macOS: a short wait ends on time, not 60 ms late | #5332 |
| 0026 | Wayland without Vulkan draws through OpenGL | #2572 |
| 0027 | Blood's own tests of what the others change, so that CI can say what a new Blood breaks | ours |

`bindings.sh` makes the C for the four Wayland protocols that 0006, 0007 and 0020 use, out of `wayland-protocols`. The build
runs it; on Linux it needs that package beside `libwayland-dev`.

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
