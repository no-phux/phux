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

## Blood's `ui`

- Accessibility is not built on Linux, and the text of a terminal is not in its tree.
- `ui.desktop` (notifications, links, files on the clipboard) does nothing on Linux.
- No input method on X11, and the window class comes from the program's file name.
- 256 images in a window at most.
- A pane in two windows keeps its images in one of them.
- No primary selection on Linux, so a middle click pastes nothing. No system beep.
- The label of a link under the pointer is cut at the pane's width. The question before it opens has all of it.
- A size that the program gives a window makes no resize event.
- One cell size for all windows: on two screens of different scale, one of them is measured for the other.
- `ui` needs wgpu-native, which a package cannot bring.

Changed by our patches: buttons other than the left one, sideways scrolling, Mac menus, dropped files, and
reading the accessibility tree as text.
