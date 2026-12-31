# What stands in the way

## The phux server

Not on a 2.0 server: keeping the computer awake. A pane learns of another branch once its own program settles, not when a
pane beside it changes the branch. A session that is not back yet is made anew by its name.

As phux wants it: a saved command is started again only by the person (`docs/recovery.md`); text from before a restart needs
`[restore] scrollback`.

## The app

- **A line that is found** in another pane is looked for again by its text there, so of two equal lines the newest is shown.
- **Panes of two computers** share a window, never a tab. Not tried with two live servers.
- **"Sign in"** and bringing the port of an ssh computer here are tried with a stand-in `ssh` only. A typed password is
  in no file, argument or log, but Blood cannot overwrite a string in memory.
- **Files** are read as text up to 1 MB, pictures up to 8 MB. `view-file` cannot read a path that begins with `~`; a
  click on one can.
- **Pages** take no right click, no pointer that only moves, no input method, and have no address field. A reader hears
  their name only.
- **A hidden tile** of any kind is looked at only by giving it a place, which everybody in the session sees.
- **Several keys one after the other** are written in `desktop.toml` by hand.
- **The quick terminal** has no key of its own on Wayland: the desktop runs `phux-blood --quick`. There it is in the middle
  and stays until it is asked for again, and on GNOME it is an ordinary window. The app has to run.
- **"What Is New"** opens the page of all releases.
- **Packages** need macOS 14.4 or glibc 2.35. Nothing older than macOS 15 was tried.
- **Keep the computer awake** for another computer is set there. A choice made here ends when the server stops.

What the Rust app for Mac and Linux had and this one does not:

- **Quick Look** on a path: a linked picture or text file does not open beside the pane.
- **AppleScript** and **Shortcuts** (App Intents).
- **Handoff**: the pane in front is not offered to the iPhone.
- **Pinned sessions.**
- **A popup** that runs one command. An old key for `popup` is not taken over.
- **A trackpad's** pinch and swipe.
- **A composer** for the chief of staff, and its key.
- **First-start pages** for permissions: the app says one line that points to Find.
- **Secure keyboard entry** has no command to switch it on by hand.
- **A plugin** cannot draw a panel of its own: it shows words in the list and rows for the panes, and asks with a list or a line.

## Blood's `ui`

- No call brings a window to the front, so a link or a second start does not.
- It finds `plan.md` in a pane, but not `Makefile` or a name with spaces: those are not underlined, and a click asks the
  pane's computer whether they are files. The label of a link is cut at the pane's width; the question before it
  opens has all of it.
- Readers on Linux: a terminal's cursor is told as the end of the text; no boxes of characters, no links in a text, no
  tables, and all of a screen that scrolls counts as new. Tried with the library that Orca uses, not with Orca.
- Text cannot be selected across the rows of a list, so the changes copy a file's whole diff.
- 256 images in a window at most, and a pane in two windows keeps them in one.
- Letters that no font of `font-family` has come from the font the system chooses, and icons (letters of private use) from
  one the app brings, as do all icons when only one of its fonts is installed.
  `font-weight`, `font-features` and `cell-width` of `[rune]` are not read, `cursor-blink` only for `"off"`. Emoji of
  COLRv1 alone are outlines on Linux.
- Without a graphics card every change draws the whole window, about 30 ms for 1000 by 640 points (Blood #4946). `ui` does
  not say so, so motion does not rest there.
- X11: a minimised window goes on drawing (Blood #4738), one scale for all screens, read when a window opens, a copy is gone
  when phux closes unless there is a clipboard manager, and no window without a Vulkan driver.
- Linux: a program does not hear that a key was let go (Blood #3340), a copied file is pasted as text, a bell needs
  `canberra-gtk-play`, and the window class is `Phux-blood`.
- **X11: no window lets the desktop through.** Its windows open without alpha, and `ui` does not hear whether there is a
  compositor. So `glass` without a picture does nothing there, nor on Wayland without a Vulkan driver.
- A middle click pastes into panes only.
- Not tried by a person: the number on the Dock, Option as Alt, and real input methods.
