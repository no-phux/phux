# Keys, lists and menus

How the desktop app's lists, pickers and menus answer the keyboard and the
pointer. The chords themselves are in [Desktop app shortcuts](../../docs/reference/app-keys.md) and in
**Keyboard Shortcuts** in the palette.

## Moving through a list

On desktop the command palette opens with work needing attention, recent
sessions and common commands. Start typing to search the full catalog.
The Return hint follows the highlighted result. In the terminal, **Menu**
or **Shift+F10** opens pane actions at the text cursor.

The command palette and the pickers built on it (Insert Path, Change Theme,
Switch Session, the inbox) share these keys:

| Keys | Moves the pick |
| --- | --- |
| ↓, Tab | to the next row, round from the end |
| ↑, ⇧Tab | to the row before, round from the start |
| ⌃N, ⌃J (macOS) | to the next row |
| ⌃P, ⌃K (macOS) | to the row before |
| Page Down / Page Up | a page down or up, stopping at the ends |
| Home / End | to the first or last row, while the field is empty |

With text in the field, Home and End move the caret instead. Off macOS,
Control is the command key, so the Control letters stay with their commands.

Typing in the general palette never re-themes the window. A theme row shows
its theme only once the pick moves onto it; typing again puts the old theme
back, and Escape always does. **Change Theme** previews as the highlight
moves, as before.

## Right-click menus

Each menu opens at the pointer, takes the arrows, Home, End, Return and
Escape, and acts on what was right-clicked, never on whatever is selected.

- **A pane**: Copy, Paste, Screenshot to Terminal and Select All; Find; Split
  Right, Split Down, Split on Another Host, **Zoom Pane** and **Move Pane to
  New Tab** (out of its split, into a tab just after its own); **Close Other
  Panes** and Close Terminal.
- **A tab**: **Rename Tab…**, **Lock Tab** or **Unlock Tab**, **Move to
  Session ▸** (the other local sessions, in the sidebar's order), then
  **Close Other Tabs**, **Close Tabs to the Right** and **Close Tab**.
  Right-clicking a tab in the background leaves the tab on screen where it
  is, as Safari and Finder do. A row shows its chord only on the active
  tab's menu, since the chord acts there.
- **A sidebar session**: see [Sidebar navigation](./SIDEBAR.md).

Closing several tabs asks once when any of them is busy. Locked tabs stay
open. Each closed tab can come back with Undo Close (⇧⌘T, File ▸ Undo Close,
or the toast's Undo) one at a time, leftmost first, each where it stood.

## Undo Close

Closing a pane, a tab or a session leaves its program running, with its
scrollback, for the time limit in Settings ▸ Terminal ▸ Undo Close time limit
(Off to 10 minutes, default 1 minute). Until then ⇧⌘T, File ▸ Undo Close, the
palette's Undo Close ("undo" or "reopen") or the toast's Undo brings back the
newest close: a pane into its split, a tab where it stood, a session in the
sidebar. With nothing closed in this window, it brings back the server's
newest close, from another window, a phone, or `phux reopen`. The server
keeps the time limit, so quitting the app doesn't end it early; past it the
program ends and its scrollback is gone. A server too old for Undo Close
gets the older 30-second reopen of whole tabs only.

Settings ▸ Terminal ▸ Closing last tab chooses whether closing a session's
last tab keeps the session open and empty, with a New tab button (the
default), or closes the session; new sessions follow it when their program
exits too.

Close Other Tabs, Close Tabs to the Right, Move Pane to New Tab and Close
Other Panes are also in the palette with no chord of their own; bind one in
`[rune.keys]` as `close-other-tabs`, `close-tabs-to-right`,
`break-pane-to-tab` or `close-other-panes`.

## Key sequences and modes

`[rune.keys]` binds sequences such as `"ctrl+b>v"` and key modes such as a
resize mode, with a which-key panel after the first key; see
[Rune sequences and modes](../../docs/keys.md#rune-sequences-and-modes).

## Settings → Keyboard

Every command the palette lists has a row with its shortcut. Click the
shortcut and press the new keys: Escape cancels, Backspace removes the
shortcut, and a chord needs ⌘, ⌃ or ⌥ (Ctrl, Alt or Super off macOS).
Chords the system keeps for itself, such as ⌘Q, ⌘H and ⌘Tab, are refused
with the reason.

A recorded shortcut replaces the command's old one. When another command or
a plugin action already answers to the chord, the row asks first: **Use New
Shortcut** moves the chord to this command, **Keep Previous** leaves both as
they were. A plugin's chord counts even while the plugin is not loaded. A
changed row has a **Restore Default Shortcut** button.

Each change is saved under `[rune.keys]` in `config.toml` at once, the rest
of the file untouched, so every window, the next launch and `phux config`
see it: a new chord is a line such as `"super+u" = "close-tab"`, and an
old built-in chord let go is `"shift+super+w" = "none"`. Restoring removes
those lines. Sequences such as `"ctrl+b>v" = "split-right"` stay in the
file through every record, Backspace and restore; the recorders take single
chords.
