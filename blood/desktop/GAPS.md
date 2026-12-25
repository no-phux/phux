# What stands in the way

## phux

- **Search in the whole history.** The server cannot search. The app reads a pane's text with `GET_SCREEN`,
  one pane at a time. Wanted: a command that takes a text, whether case counts, and optionally panes and a most
  number of answers; it returns, newest first, the pane, the line counted from the oldest kept one, the column,
  the line's text, and how far back it looked, with a cursor for more.
- **Sizes stay when a pane is hidden.** A window that closes gives back the size it gave a pane (`give_back_size` in
  `phux-server`, branch `fix/sizes-given-back`). A view that hides a pane and stays does not: it would have to say so
  with `SET_METADATA(phux.view.size-release/v1)` on the pane, as it does for the size lock. An older server ignores a
  key it does not know. `RESIZE_TERMINAL` with 0 by 0 will not do: an older server makes that 1 by 1.
- **Which agents are installed.** The server does not say. The form for a new pane looks on this computer itself;
  for another one it proposes the agents that run there now.
- **2.0: a program for a new pane.** This client only knows how to start the shell there, and says so.
- **2.0: what runs in a pane.** The server does not say, so closing always asks. Its undo takes back the newest
  close only.
- **Panes that did not come back** after a restart of the server are started again only when the person says so. That is
  phux's own rule (`docs/recovery.md`): it starts shells and trusted agents by itself, and a saved command never.
- **Two views on one tab** have one size: that of the one that had the keyboard last. The other shows the end of it when
  it is smaller.
- **Panes of two computers** share a window, never a tab: such a move is kept by this window.
  Not yet tried with two live servers: `scripts/computers.desk` has the stand-in `ssh` for a script that does.
- **Tabs of other sessions on a 2.0 server.** It says how many tabs a session has, but not what is in them, to
  a client that shows another session. The list has only the names there.

- **Opened folders and links.** The window is not brought to the front for a link, nor when the app is started a second time,
  since `ui.Window` has no call for it. On Linux a link is an argument. A link waits ten seconds for the server,
  also when the person has gone on to something else.
- **2.0: changes and files.** That server has no question for what Git says of a pane, nor for a file, so the panel says
  so.
- **Files are read as text**, the first megabyte of them: Markdown is drawn, and its pictures are links. A path that begins
  with `~` cannot be read, as only the shell there knows whose home it is.
- **A path without a line number is no link.** `ui` finds `plan.md:1` in a pane and not `plan.md`. `view-file` and
  a program's own link open both.
- **Pages and documents.** Not on a 2.0 server. A page is as wide as the browser made it: the panel does not ask for
  another size. No right click, no pointer that only moves, no letters of an input method, and no address field. A page
  of which the program has ended says so at the next prompt, when it is opened again, or when it is used. The tree of a
  page is for agents and is not read out, so a screen reader hears only its name.
- **Long files.** Of a text the first 1 MB is there, with a word about the rest. A picture is shown up to 8 MB, never
  larger than it is, and one with clear parts stands on the ground of the theme.
- **Changes while an agent works.** No server tells that a file was written. The panel reads again when the agent stops, the
  folder is another, it is opened, or the person asks.
- **Old text after `phux server restart`** is gone: the server keeps it only with `[restore] scrollback`, which is off by
  default. The app shows what the server has.
- **2.0: a session that is not there yet** is made anew by its name, also when the server is still bringing it back.
- **"Sign in" is tried with a stand-in `ssh` only** (`scripts/sign-in.desk`): it refuses once and lets one in after the
  dialog was answered. How a real computer asks for a password or a new key is not tried.
- **The port of an ssh computer is brought here by its open login** (`ssh -O forward`). That is tried with the
  stand-in only.
- **A typed password is not wiped from memory.** It is in no file, argument or log, and is dropped with the answer,
  but Blood has no way to overwrite a string. Its field takes text at the end only, and a paste.
- **A shell is called by its last command only when it marks its commands** (OSC 133) and its session is open here. The
  server does not tell the last command of a pane that nobody shows.
- **Several keys one after the other** are written in `desktop.toml` by hand. The page of keys changes a single key only.
- **A question whose program is gone** is known by the server only for shells that turn line mode off at their prompt. Dash does
  not, so such a question stays until it is dismissed. Wanted: the shell's own prompt mark, or the end of the program
  that asked.
- **Keep the computer awake** is for the computer whose server it is. For another one it is set there. The server drops a
  choice made here when it stops, and reads the file at its next start.
- **Beside the old app** on one server, each tells of a question by its own notice, since neither knows of the other.
  Notices can be switched off in the settings of one.
- **The quick terminal** opens on its key under X11 and on a Mac. Wayland gives no program such a key:
  the desktop has to run `phux-blood --quick`. The portal for this (GlobalShortcuts) is not used; wlroots has none.
  - On Wayland it opens in the middle of the screen, not at the top, and stays until it is asked for again, since it
    holds the keyboard. A desktop without layer shell (GNOME) shows an ordinary window.
  - A dialog of the system that is opened from it closes it, as anything does that takes the keyboard.
  - The app must run. With the key, closing the last window only hides it; nothing listens after Quit.
  - Its session `quick` is known by its name only, as in the old app. The one of a far computer is listed.
- **"What Is New"** opens the page of all releases, since the blood channel has no page of its own for a version.
- **Packages.** macOS 14.4 is the oldest that Blood builds for, and GitHub has no Mac with macOS 14, so nothing older than
  15 was tried. A Linux without glibc 2.35 is refused by the installer.
- **phux's settings are shared with the Rust app**, by plan: theme, notifications and the `[rune]` keys of
  `config.toml`. A change in one app is one in both.

## Blood's `ui`

- Screen readers on Linux read the panes, the list and the dialogs, press, and hear new output. Not there: the real
  place of a terminal's cursor (it is told as the end of the text), the boxes of single characters, a change of the
  text or the selection by the reader, links in a text, and tables as tables. When the screen scrolls, all of it
  counts as new. Not tried with Orca itself, only with the library that it uses.
- Text cannot be selected across the rows of a list, so the changes copy a file's whole diff.
- `ui.desktop` (notifications, links, files on the clipboard) does nothing on Linux.
- The window class comes from the program's file name: `Phux-blood`, not the id that Wayland has.
- 256 images in a window at most.
- A pane in two windows keeps its images in one of them.
- A middle click pastes into panes, not into a field of the app's own. A bell is heard only
  where `canberra-gtk-play` is installed.
- A file copied on Linux is pasted as the text its file manager gives; only a Mac tells files apart.
- Letters from fonts that the chosen one lacks come from the system's choice. `font-weight`, `font-features` and
  `cell-width` of `[rune]` are not read, and `cursor-blink` only for `"off"`.
- What was copied on X11 is gone when phux closes, as X11 works, unless the desktop has a clipboard manager.
- On X11 a computer without a Vulkan driver opens no window, and says so (wgpu's OpenGL can not draw there). Wayland
  falls back to OpenGL.
- Without a graphics card every change draws the whole window (Blood #4946): a pane that scrolls takes 62 % of one
  processor, an idle one nothing.
- A minimised window on X11 goes on drawing what changes (Blood #4738).
- Linux does not tell when a key is let go, so a program that asks for that hears nothing (Blood #3340).
- The label of a link under the pointer is cut at the pane's width. The question before it opens has all of it.
- A size that the program gives a window makes no resize event.
- Without a graphics card every change draws the whole window on the processor, about 30 ms of it for 1000 by 640 points.
  `ui` does not say which kind it has, so motion does not rest there.
- X11 has one scale for all screens (`Xft.dpi`), read when a window opens: a later change needs a new window.
- "Open With" and folders dropped on the icon of the app need `CFBundleDocumentTypes` in its Info.plist: `public.folder`
  and `public.item`, role Viewer, rank Alternate, as the Rust app has. The app takes both; packaging has to add it.
- `ui` needs wgpu-native, which a package cannot bring.
- Not tried in the whole app on a Mac: the number on the Dock, and Option as Alt. A run on a Mac uses the rest as a
  person does (`patches/probe/whole.sh`).
- Not tried with an input method that people use, only with stand-ins on X11 and Wayland: composing, committing,
  and that Return and Escape stay with it. Windows and the Mac were not tried.
- Emoji on Linux need a font of bitmaps or of COLRv0, such as Noto Color Emoji. With one of COLRv1 alone they are outlines.

Changed by our patches: buttons other than the left one, sideways scrolling, Mac menus, dropped files, and
reading the accessibility tree as text.
