# End state: the desktop and phone app

What "done" looks like for Rune's chrome. Every visual change aims here, and
[VISUAL_REVIEW](./VISUAL_REVIEW.md) is how a change proves it moved closer.
The bar is the calm, native feel of the best Mac terminal apps: when you
update, nothing looks generated, nothing jumps, and nothing needs explaining.

Judge against a live build (`cargo run -- --socket … --snap`), never only a
headless gallery frame. Gallery frames skip traffic lights, hover, and font
rendering on a real display.

## The test

Open the app, make a split, open the palette, open Settings, fold the
sidebar, close a session. A person who has used a polished Mac app finds
nothing to point at: no misaligned edge, no odd colour, no stutter, no word
that reads like a log line.

## Window

- One surface. With the sidebar folded and a single pane, the terminal runs
  to the window edge, and the traffic lights and sidebar toggle float over
  it on the terminal's own ground.
- The titlebar row holds, left to right: lights, sidebar toggle, then the
  session's title. Everything in that row shares one centre line. With the
  sidebar folded, the session's tabs take the title's place, each led by
  the same tile its sidebar row has.
- The terminal's text starts on the same left edge as the title above it.
- Splits sit on the window ground. A wider neutral edge marks the focused
  pane, even when forced colours give both edges the same ink. Every pane
  stays fully legible.
- Each pane of a split, and a zoomed pane, has a title row: its glyph and
  name, then split, zoom and close, muted on the trailing edge. The focused
  pane's row takes the current wash. With "Show toolbar on hover" the row
  floats over the pane under the pointer instead of taking a line. A lone
  pane has none; the title bar names it.
- A question that holds an action (close, paste, clipboard) is a sheet
  dropped from the top of the panes over a frosted scrim, never a strip
  over live text. It names a terminal as the sidebar does, and each button
  shows its key as a keycap beside its word.

## Sidebar

- The rail narrows in tight windows and grows on wide ones. One word column
  aligns machine names, headings and rows; status and path detail give the
  title line room. Real multi-member tabs keep their inline pane controls.
- A flat fill marks the selected row; hover is lighter. A leading mark
  carries machine identity or the selection cue in increased contrast.
- The opaque rail has a subtle matte tone. Its one inset footer rule
  separates creation from navigation; colour carries identity and state.
- One list of work: each row is a tab or screen-addressable resource no tab holds,
  led by its identity and named after its task.
- Declared program/config glyphs take precedence, then declared tool logos,
  then a neutral resource-kind fallback. Only real multi-member tabs show
  shallow edges behind the identity. A badge carries the state's glyph and
  tone; only a state worth telling has one.
- Group headers are small and restrained, aligned to the rows' identity column.
  Local contents are always visible, without arrows or an empty gutter.
  Singles share their row with a separately actionable session context.
  Their close button waits under the pointer; attention summaries are unboxed.
  Terminal ancestry never invents a split. Other machines open a lazy glance
  through their labelled name/count, without an arrow.
- On macOS the machine menu has a readable full-width row below the native
  controls, with search and Inbox beside it. Native control clearance is not
  traded for a less-truncated label. Windows without that leading reservation
  keep a single header row.
- Search is an icon beside the Inbox; the list starts below the machine header.

## Popovers, menus and the palette

- One radius family: the inner row radius is the popover's radius minus its
  padding, so corners nest.
- The filter aligns with result titles, with scope and count out of the
  typing lane. A flat fill marks the keyboard pick and a check marks the
  item already in use. Shortcuts read as quiet text.
- Width fits the longest title and its shortcut, never truncating a word.

## Settings

- Related settings share a reading surface. Space and headings group the
  rows; inset rules separate neighbors without boxing in each group.
- Section headings align with row text. Values and descriptions have
  less weight than headings.
- Row separators are inset to the text, never full-bleed.
- Every control in a column ends on the same right edge.
- Destructive actions are tinted text on a faint tint, not a solid red block.

## Motion

- Frequent actions such as switching tabs or splits respond immediately.
  Drawers slide, popovers scale from their anchor, and toasts rise and fade.
- Related things move on one spring, so no edge overshoots its neighbour.
- Nothing lands more than one frame late, and Reduce Motion lands at once.

## Phone

- Targets are at least 44 points, with the reachable actions at the bottom.
- The Inbox, the sessions sheet and Settings share the desktop's card,
  row and radius rules at touch size.

## Coming from another app

`phux migrate` reads tmux, zellij, Ghostty, herdr and Rex configs and hands
the result to your agent ([migrate](../../docs/config.md#coming-from-another-multiplexer)). Onboarding
offers it on the first run, so "take me from X to phux" is one step.
