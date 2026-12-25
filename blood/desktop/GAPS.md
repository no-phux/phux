# What stands in the way

## The phux server

Wanted from it, each with code of ours that goes when it comes:

- **Search in the whole history.** The app reads one pane after the other with `GET_SCREEN`. Wanted: a text, whether case
  counts, panes and a most number of answers; back come pane, line, column, the text of the line, how far it looked and
  a cursor for more.
- **Sizes of hidden panes.** A window that closes gives its sizes back, a view that hides a pane does not
  (`phux.view.size-release/v1`). Two views on one tab have the size of the one that had the keyboard last.
- **Which agents are installed** on another computer: the form proposes those that run there now.
- **The last command of a pane that nobody shows.** A shell is called by it only when it marks its commands (OSC 133).
- **That a question's program is gone.** Known only for shells that turn line mode off at their prompt, so not for dash.
- **That a file was written.** Changes are read again when the agent stops, the folder is another, or the person asks.

Not on a 2.0 server: a program for a new pane, what runs in a pane (so closing always asks, and undo has the newest close
only), changes, files, pages and documents, and what is in the tabs of other sessions. A session that is not back yet is
made anew by its name.

As phux wants it: a saved command is started again only by the person (`docs/recovery.md`); text from before a restart needs
`[restore] scrollback`; theme, notifications and `[rune]` are shared with the Rust app, which also gives its own notices.

## The app

- **Panes of two computers** share a window, never a tab. Not tried with two live servers.
- **"Sign in"** and bringing the port of an ssh computer here are tried with a stand-in `ssh` only. A typed password is
  in no file, argument or log, but Blood cannot overwrite a string in memory.
- **Files** are read as text up to 1 MB, pictures up to 8 MB. A path that begins with `~` cannot be read.
- **Pages** take no right click, no pointer that only moves, no input method, and have no address field. A reader hears
  their name only.
- **Several keys one after the other** are written in `desktop.toml` by hand.
- **The quick terminal** has no key of its own on Wayland: the desktop runs `phux-blood --quick`. There it is in the middle
  and stays until it is asked for again, and on GNOME it is an ordinary window. The app has to run.
- **"What Is New"** opens the page of all releases.
- **Packages** need macOS 14.4 or glibc 2.35. Nothing older than macOS 15 was tried.
- **Keep the computer awake** for another computer is set there. A choice made here ends when the server stops.

## Blood's `ui`

- No call brings a window to the front, so a link or a second start does not.
- It finds `plan.md:1` in a pane and not `plan.md`. The label of a link is cut at the pane's width; the question before it
  opens has all of it.
- Readers on Linux: a terminal's cursor is told as the end of the text; no boxes of characters, no links in a text, no
  tables, and all of a screen that scrolls counts as new. Tried with the library that Orca uses, not with Orca.
- Text cannot be selected across the rows of a list, so the changes copy a file's whole diff.
- 256 images in a window at most, and a pane in two windows keeps them in one.
- Other letters come from the font the system chooses. `font-weight`, `font-features` and `cell-width` of `[rune]` are
  not read, `cursor-blink` only for `"off"`. Emoji of COLRv1 alone are outlines on Linux.
- Without a graphics card every change draws the whole window, about 30 ms for 1000 by 640 points (Blood #4946). `ui` does
  not say so, so motion does not rest there.
- X11: a minimised window goes on drawing (Blood #4738), one scale for all screens, read when a window opens, a copy is gone
  when phux closes unless there is a clipboard manager, and no window without a Vulkan driver.
- Linux: a program does not hear that a key was let go (Blood #3340), a copied file is pasted as text, a bell needs
  `canberra-gtk-play`, and the window class is `Phux-blood`.
- A middle click pastes into panes only.
- Not tried by a person: the number on the Dock, Option as Alt, and real input methods.
