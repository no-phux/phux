# phux's changes to Blood's window kit

`bun tools/main.ts desk` applies these patches to Blood's `ui` packages at the pinned commit. They are
phux's own; none has been offered to Blood.

What can be written beside `ui` is in [`../native`](../native), where a new Blood cannot conflict with
it (`AppHost`): the menu bar of the Mac, opened links, files and folders, and Services; notifications, file
dialogs and drops on the Mac and Linux; on the Mac the keyboard for the window that is left, and short
waits that end on time; on Linux screen readers, pictures from the clipboard, what was selected
last, X11's input methods and keys that work in every program. A patch is for what only `ui` can do, and keeps its code in new files where it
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
| 0001 | Linux, for the C in `../native`: `blood_linux_tap` hears what the display says to a window before `ui` does, `blood_linux_native` hands out the window, `blood_linux_ime` takes composed text | #159 |
| 0002 | Linux: both axes, and the phases of a touchpad, with the parts of a movement that one event cannot say | #687 |
| 0003 | Linux: an app that taps the window gets Ctrl+Q and F11 | #4339 |
| 0004 | macOS: `blood_ui_set_option_is_alt` names the Option keys that type no letter while an input method is on | #6239 |
| 0005 | The side buttons of a mouse, also for programs in a terminal | #3940 |
| 0006 | Wayland: `EV_PREEDIT` and `EV_COMMIT` through text-input-v3 | #174 |
| 0007 | Wayland: sharp letters at a scale of 1.25 or 1.5 | #175 |
| 0008 | `PaneState.scroll_by(points, now)`: the scrollback stops between two rows | #6236 |
| 0009 | `PaneState.own_overlays`: the app draws the find bar and the paste question | #6237 |
| 0010 | `Cmds.unseen`: a message that changed nothing to be seen causes no frame | #6238 |
| 0011 | Linux: letters that the font lacks come from an installed one; colour emoji; marks join their letters | #2861 |
| 0012 | The lines of boxes in a terminal lie on whole pixels of the screen, equally thick in every cell | #6235 |
| 0013 | macOS: screen readers get every row of a terminal, and the focus on it | #4340 |
| 0014 | `Runner.with_access(window)`: what a screen reader gets, which `../native` tells the readers of a Linux, and tests read | #173 |
| 0015 | `Window.font` takes `ui.FONT_SLANTED` with a weight, and on macOS `monospace` for the system's own font, and more names for the letters that the first lacks; `Window.font_has` | #6419 |
| 0016 | macOS: a window that nobody sees draws nothing | #6241 |
| 0017 | Wayland without Vulkan draws through OpenGL | #2572 |
| 0018 | Linux: the quick terminal has no title bar on X11, and keeps the keyboard on Wayland | #6411 |
| 0019 | Blood's own tests of what the others change, so that CI can say what a new Blood breaks | ours |
| 0020 | `view_pane_at` draws one moving cursor while the terminal, its text and its input position stay on the grid | ours |
| 0021 | `Cmds.inert` lets a timer or socket end a wait without rebuilding a resting scene whose input routes are unchanged | ours |
| 0022 | `PaneState.bold_is_bright` and `bold_fg`: the colour of bold text, and `bolded` for letters that the app draws | ours |
| 0023 | macOS: a window takes a new display link and paints when the Mac or a screen wakes and when the displays change, as the old link may never tick again | ours |
| 0024 | A path in a terminal is a link without a line number too, when it is rooted or its name ends as files do | ours |
| 0025 | `PaneState.behind`: a pane lies on a picture, a gradient or the desktop, and its text keeps its contrast to all of that. `ink_on` says the color | ours |
| 0026 | Wayland: `blood_linux_see_through` lets the desktop show where a window draws nothing, for `../native` | ours |

`bindings.sh` makes the C for the Wayland protocols of 0006, 0007 and `../native` out of `wayland-protocols`. The build
runs it; on Linux it needs that package beside `libwayland-dev`.

## To change one

Commit on a checkout of Blood at the pin, one commit a patch, and write them again:

```sh
git format-patch --no-signature --zero-commit --no-stat -N --full-index -o DIRECTORY PIN
```

`probe/whole.sh` uses the app on a Mac as a person does; the workflow `desk-ui-proof` runs it.

## Still missing

- Drops on Windows.
- Releases of keys on Linux, which the kitty keyboard protocol can report.
- Linux: `ui.desktop` is a stub: use `AppHost` for notices and dialogs. Nothing stores credentials.
