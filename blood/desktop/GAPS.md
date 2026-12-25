# What stands in the way

## phux

- **Search in the whole history.** The server cannot search. The app reads a pane's text with `GET_SCREEN`,
  one pane at a time. Wanted: a command that takes a text, whether case counts, and optionally panes and a most
  number of answers; it returns, newest first, the pane, the line counted from the oldest kept one, the column,
  the line's text, and how far back it looked, with a cursor for more.
- **Sizes stay.** A view cannot take back the size it gave a pane. After it hides or closes, the pane keeps
  it until another client sends one, and typing there does not.
- **Which agents are installed.** The server does not say. The form for a new pane looks on this computer itself;
  for another one it proposes the agents that run there now.
- **2.0: a program for a new pane.** This client only knows how to start the shell there, and says so.
- **2.0: what runs in a pane.** The server does not say, so closing always asks. Its undo takes back the newest
  close only.
- **Panes of two computers** share a window, never a tab: such a move is kept by this window.
  Not yet tried with two live servers: `scripts/computers.desk` has the stand-in `ssh` for a script that does.

  The smallest change, in `phux-server` alone, about 60 lines with a test. The server already keeps what each
  client asked for (`explicit_sizes`) and which client was used last (`active_seq`).
  1. One function, `give_back_size(client, pane)`: forget the client's entry. If the pane has the size of that
     client (`sized_by`), give it the entry of the attached client that was used last and has one, as
     `handle_size_lock` does when it claims. If there is none, the size stays.
  2. It is called for each entry of a client that goes away, beside `clear_sized_by`. This alone mends the
     closed window, for every client and without a word in the protocol.
  3. It is called for a pane that a view no longer shows. The view says so with
     `SET_METADATA(phux.view.size-release/v1)` on the pane, as it does for the size lock. An older server
     ignores a key it does not know. `RESIZE_TERMINAL` with 0 by 0 will not do: an older server makes that 1 by 1.

  A size lock of another view stands as before. Nothing changes for clients that never ask for a size.
- **Tabs of other sessions on a 2.0 server.** It says how many tabs a session has, but not what is in them, to
  a client that shows another session. The list has only the names there.

- **Opened folders and links.** `phux://connect` links are refused with a word; the Rust app offers to pair. The window
  is not brought to the front for a link, since `ui.Window` has no call for it. A link waits ten seconds for the server,
  also when the person has gone on to something else.
- **Old text after `phux server restart`** is gone: the server keeps it only with `[restore] scrollback`, which is off by
  default. The app shows what the server has.
- **2.0: a session that is not there yet** is made anew by its name, also when the server is still bringing it back.
- **Not tried live:** the button "Sign in", which needs a computer that refuses a key.
- **A computer far away that is lost** is tried again by itself; the list says "not reached" and has no button to try now.
- **`computers.desk`, `typing-far.desk` and `typing-cut.desk` are left out with an older phux.** CI installs the
  published blood build, which has no `host-pipe` yet. They must run there as soon as it has.
- **Before the Linux app is published: its notices.** The app compiles protocol files from Blood's `pkg/ui/linux` whose
  licences ask for their notice in what we ship: `xdg-shell`, `xdg-decoration-unstable-v1` and `cursor-shape-v1`
  (wayland-protocols, MIT), `wlr-layer-shell-unstable-v1` (HPND, in Blood's own notices only since #4465), and
  `text-input-unstable-v3` from our patch 0008, which has its licence only at the top of the files. phux's
  `THIRD-PARTY-NOTICES.md` has none of them, and `tools/src/dev/blood-notice.ts` checks only the engine. Wanted: the
  texts in the package, and a check like the engine's. What else the app carries, such as wgpu-native, was not looked at.

## Blood's `ui`

- Screen readers on Linux read the panes, the list and the dialogs, press, and hear new output. Not there: the real
  place of a terminal's cursor (it is told as the end of the text), the boxes of single characters, a change of the
  text or the selection by the reader, links in a text, and tables as tables. When the screen scrolls, all of it
  counts as new. Not tried with Orca itself, only with the library that it uses.
- Without a name for a reader, in our own code: the finder's field, which gets the focus (what is typed is not told
  either), the rows of the finder, and the buttons that are only a picture. `View.describe` gives them one.
- `ui.desktop` (notifications, links, files on the clipboard) does nothing on Linux.
- The window class comes from the program's file name.
- 256 images in a window at most.
- A pane in two windows keeps its images in one of them.
- No primary selection on Linux, so a middle click pastes nothing (Blood #4739). A bell is heard only
  where `canberra-gtk-play` is installed.
- A file copied on Linux is pasted as the text its file manager gives; only a Mac tells files apart.
- Letters from fonts that the chosen one lacks come from the system's choice. `font-weight`, `font-features` and
  `cell-width` of `[rune]` are not read, and `cursor-blink` only for `"off"`.
- What was copied on X11 is gone when phux closes, as X11 works, unless the desktop has a clipboard manager.
- On X11 a computer without a Vulkan driver opens no window, and says so (wgpu's OpenGL can not draw there). Wayland
  falls back to OpenGL.
- On X11 the window is drawn at 100 %, whatever scale the desktop has (Blood #2268, with a patch there). Wayland
  follows the scale of the screen the window is on.
- Linux does not tell when a key is let go, so a program that asks for that hears nothing (Blood #3340).
- On Linux a click is timed when the app reads it, not when the hand made it: on a machine that is busy for
  longer than 0.4 s two clicks may count as one each.
- The label of a link under the pointer is cut at the pane's width. The question before it opens has all of it.
- A size that the program gives a window makes no resize event.
- One cell size for all windows: on two screens of different scale, one of them is measured for the other.
- `ui` needs wgpu-native, which a package cannot bring.

Changed by our patches: buttons other than the left one, sideways scrolling, Mac menus, dropped files, and
reading the accessibility tree as text.
