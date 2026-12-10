# Accessibility

What the Rune window gives a screen reader, a keyboard alone and the
system's display settings, and what it does not yet.

## Screen readers

With VoiceOver (or another screen reader) running, each terminal is a
read-only text area named by its pane: its title, its agent's state and its
place ("pane 2 of 3"). Its caret sits at the terminal cursor, so it reads by
line, word and character from the prompt, as Terminal.app does. It never
takes the keyboard, and the pointer still selects in the terminal.

- An agent that asks, finishes or fails anywhere is said once, at once when
  it needs you, unless it is in the terminal you are typing in.
- **Read new output aloud** (Settings ▸ Notifications, on by default) says
  the lines the focused terminal finishes printing, never the command you
  typed, a full-screen program or scrollback.
- The sidebar ("Sessions") and the terminals ("Terminals") are landmarks.
- A control with a chord says it as its help after its name ("New Pane
  (⌘T)"), the band over the terminal is the "Toolbar", and the Sidebar
  button is a toggle that says whether the sidebar is shown.
- ↑/↓ in the palette say each row they pick: the search field keeps the
  keys and names the picked row as its active descendant.
- A tab offers Move tab left/right and a session's heading Move session
  up/down in the actions menu; each move says where it landed, or that
  it did not move when nothing was written (offline, say).

None of the screen's words are built while no reader runs:
`rune.reader_text` counts each screen flattened for one.

## Keyboard

| Keys (macOS) | Linux | Does |
|---|---|---|
| ⌃F6 / ⌃⇧F6 | Ctrl-F6 / Ctrl-Shift-F6 | Focus the next / previous region: sidebar, tabs, terminal |
| ⌃⌘← / ⌃⌘→ | Ctrl-Alt-Shift-PgUp / PgDn | Move the tab a place left / right |
| ⌃⌘↑ / ⌃⌘↓ | palette | Move the session a place up / down |

## Display

Increase Contrast holds words to 7:1 and controls to 4.5:1 in every catalog
theme, not only phux's own: a theme whose overlay is too light for that is
deepened just enough (`phux_design::contrast_more`). Reduce Motion and Reduce
Transparency are followed too.

On a Mac the sidebar, tabs, palette and Settings also follow System Settings ▸
Accessibility ▸ Display ▸ Text size, up to 140%, when Rune next comes to the
front. A size under the default leaves them at 100%. The terminal keeps its
own text size, and Interface size (Settings ▸ Appearance) scales on top.

## Not yet

- A terminal's selection and scrollback are not offered to a reader.
- On a phone VoiceOver reaches only the native controls
  ([MOBILE_GAPS.md](MOBILE_GAPS.md)).
- On a Mac the sidebar's rows carry no index, level or open state, and no
  button says it is expanded: Rune's AccessKit adapter for macOS does not
  answer `AXIndex`, `AXDisclosureLevel`, `AXDisclosing`, `AXExpanded` or
  `AXVisibleRows` yet. The rows are all in the outline's `AXRows`.
