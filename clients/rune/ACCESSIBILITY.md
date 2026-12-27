# Accessibility

What the app gives a screen reader, a keyboard alone and the system's display
settings, and what it does not yet.

## Screen readers

With VoiceOver (or another screen reader) running, each terminal is a
read-only text area named by its pane: its title, its agent's state and its
place ("pane 2 of 3", when split). Its caret sits at the terminal cursor, so
it reads by line, word and character from the prompt, as Terminal.app does.
It never takes the keyboard, and the pointer still selects in the terminal.

- An agent that asks, finishes or fails anywhere is said once, at once when
  it needs you, unless it is in the terminal you are typing in.
- **Read new output aloud** (Settings ▸ Notifications, on by default) speaks
  the lines the focused terminal finishes printing, never the command you
  typed, a full-screen program or scrollback.
- ↑/↓ in the palette say each row they pick: the search field keeps the keys
  and names the picked row as its active descendant.

None of the screen's words are built while no reader runs:
`rune.reader_text` counts each screen flattened for one.

## Keyboard

A keyboard connected to the phone runs the app's shortcuts (`src/keys/commands.rs`).

## Display

Increase Contrast holds words to 7:1 and controls to 4.5:1 in every catalog
theme, not only phux's own: a theme whose overlay is too light for that is
deepened just enough (`phux_design::contrast_more`). Reduce Motion and Reduce
Transparency are followed too.

## Not yet

- A terminal's selection and scrollback are not offered to a reader.
- On a phone, VoiceOver works over Rune's accessibility tree in simulator
  qualification; a physical-device pass remains
  ([MOBILE_GAPS.md](MOBILE_GAPS.md)).
