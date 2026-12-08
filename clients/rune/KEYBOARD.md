# Keys, lists and menus

How the desktop app's lists, pickers and menus answer the keyboard and the
pointer. The chords themselves are in the [README](./README.md) table and in
**Keyboard Shortcuts** in the palette.

## Moving through a list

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
