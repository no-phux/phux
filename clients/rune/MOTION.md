# Motion

How a change to the app shows it moves well: the gate reads every frame, the
film shows them to a person.

```sh
just rune-motion              # every cell; prints each finding (seconds)
just rune-motion sidebar      # the cells whose name contains "sidebar"
just rune-film /abs/dir tabs  # contact sheets: /abs/dir/<cell>.png and .txt
just rune-motion phone/       # the phone's cells, driven by a thumb
```

The phone's cells (`src/motion_gate/phone.rs`) hold an iPhone-sized
window and drive it through the native host's touch path
(`mobile::touch`), a move every frame at 120 Hz: every page by its
control and by its swipe, a let-go short springing home, and the
terminal paging tabs, sessions and splits. The `-flick-` cells throw
instead (`Stage::flick`: an even speed, lifting at it in under a tenth
of a second), which a swipe's eased thumb never does: what the finger
lets go of must carry on at its speed (`desk/phone/follow.rs`), not
start again from rest, which the jerk rule sees (`phone/canvas-flick-split`
throws the canvas through the focus change it commits). A split cell
needs the session laid out (`Stage::arranged_in`); unarranged, the phone
has no pane tree and draws only the focused pane.
`phone/scrollback-top-stretch` stretches the grid past history's top and
lets it go; a coast's bounce there has no cell, since a phone scrolls
history a whole row at a time, which the gate reads as jumps, and
`a_coast_into_history_top_bounces_there` pins it instead.

The window's cells (`src/motion_gate/window.rs`) resize the window
itself, its corner dragged a step a frame (`Runtime::set_viewport`): the
panes stay flush with its edge every frame, while the sizes the programs
hear are coalesced (`desk::frame::coalesce`, budgeted in
`grid::budget`'s `window_resize` phase).

`MOTION_GATE_TIMES=1 just rune-motion phone/` prints each cell's frame
times (p50, p95, max and the frames over a 120 Hz budget): smooth on the
virtual clock is not the same as on time, and a gesture that rebuilds
the view per move shows here. A finger carrying the page, the drawer or
the canvas moves live values and asks for no view (`Tx::live_only`);
`a_dragged_page_and_a_pulled_drawer_follow_without_rebuilding` counts it.
A frame's time is its thread's own CPU time, so a machine busy with other
builds doesn't stretch it (a filmed cell falls back to the wall clock).

`just rune-motion` also sets `MOTION_GATE_BUDGET`: a phone cell fails
when its slowest frame (a page's first mount, usually) takes longer
than two 120 Hz frames, 16.7 ms, and the report names the cell, the
frame and its time. A cell that may take longer gets an `Allowance` in
`src/motion_gate/times.rs` with its ceiling and why; lower the ceiling
as the cost comes down. `phone/crowded-sessions-tap` opens Sessions over
forty working sessions, so a long inventory is held to the same budget.
Its motion is gated too: it gets `phone/sessions-tap`'s allow rows,
scoped to it and capped at exactly the findings it shows, so a new
kind of finding there, or one more of the same, fails.
A plain `cargo test` runs the gate without the budget.

## The frame budget

```sh
just rune-motion-budget            # every desktop cell, one at a time
just rune-motion-budget sidebar/   # the cells whose name contains "sidebar/"
```

`MOTION_GATE_TIMES=strict` turns those times into a gate
(`src/motion_gate/times.rs`): cells run one at a time, and a desktop cell
fails when its p95 frame runs past 8.33 ms (120 Hz) or more than one frame
in fifty runs past twice that. The recipe builds the gate under its own
`motion-budget` profile (`Cargo.toml`: optimized, no debug assertions), as
a release build runs: the ordinary test build leaves this crate at
opt-level 0, where the trackpad fling's p95 is past 30 ms and a divider
drag's past 20. Optimized, every desktop cell's p95 came in within the
budget (slowest: the trackpad fling at 5.6 ms and a divider drag at 5.0,
best of three runs at four times the cores' load), so `OVERRIDES` is
empty. A cell slower by design gets a row there with its measured p95 and
its reason, as an allow row does. The phone's cells are printed here and
held by `just rune-motion`'s own budget above. The times are each frame's
thread CPU time, which a busy machine still slows (shared caches, clock
speed), so the recipe refuses to judge (exit 3) on a machine whose load is
past its core count; CI runs it in an independent macOS job without blocking
until its baseline has held for a week. The complete optimized pass keeps its
own job budget so a cold compile cannot consume packaging's clock.

## Animation styles

Settings' Animation row (`[rune] motion`) picks Natural (the house
springs), Snappy (every spring and curve at 0.8 of its length, the same
bounce) or Off (Reduce Motion's pairs). `MotionPairs::for_style` is the one
switch. Under Off or Reduce Motion the window's root also lands every
change in its frame (`ui::view`), what rides Rune's own default springs
included.

What a key summons or switches to shows whole: the palette and every
other menu (`motion::family::menu`) and another tab
(`Desk::land_tab_change`) land in the frame their key does. A split, a
close and zoom keep a short move on the press springs (`motion::stage`),
about a tenth of a second.

Each family of floating surface enters and leaves one way
(`ui/motion/family.rs`), matching its `Surface` preset: a menu at once; a
dialog scaling up on the pop springs over a scrim fading on the same; a
bar fading where it stands as a dialog's scrim does; a drawer sliding in from the trailing edge
over a dim on the drawer springs; a phone bottom sheet or page rising whole
on the drawer springs over a dim on the same.

`MOTION_GATE_STYLE=snappy just rune-motion` runs every cell on
Snappy's springs: nothing may overshoot, cut a fade short or never settle.
Its quicker steps past the house's jerk and fade-snap pace are allowed in
`src/motion_gate/snappy.rs`, read only on that run.

## The cells

Scenario modules live under `src/motion_gate/` (desktop chrome, overlays, panes,
phone, sheets, sidebar, tabs, gestures, history, launch, switching and window).
A command with no chord is run as a person runs it, from the palette (`Stage::pick`).

## The loop

1. Write or find the cell: `src/motion_gate/<surface>.rs`. A cell is one
   scenario on [`Stage`](./src/motion_gate.rs): the populated window
   (`test_support::scene`) at rest, then what a person does
   (`Stage::press`, a command's real chord, or `Run::act` with a pointer)
   and what the server says (`Stage::arrive`, which asks for motion as
   `poll` does).
2. `just rune-motion <cell>`. Each finding names a rule (see
   `rune::motion_gate::RULES`: pop-in, jump, flicker, snap, overshoot,
   never-settles…), the element's path, the frame and the cell.
3. `just rune-film /abs/dir <cell>`, then look at the PNG. The gate can't
   see taste: content squeezed instead of clipped, things moving on
   different springs, a motion that is technically smooth but too slow.
   The `.txt` maps each tile to its frame and time.
4. Fix the cause, not the frame. Motion goes through `src/ui/motion.rs`
   (the policy test enforces it); springs are tokens.
5. A finding that is the design goes in the surface's `allow()` with why,
   capped with `.max(n)`, so it can't quietly cover the next ten.

## What the harness is

`test_support::live` builds the app's own runtime, as a window does: Rune
lands a change no input caused in one frame unless the commit asks for
motion. `test_support::app` (most older tests) animates every change
whoever caused it, so a motion test that passes there can still snap in
the app. Use `live` for anything about motion.

The live window never runs the app's `setup` or `poll`: they reach this
machine's server, machines and plugins. Its poll only keeps the clock
and takes down a toast whose time is up, as the app's does.

## What the gate can't catch

Rune counts news that lands without motion as deliberate, so "this should
have animated" needs its own test (`desk/arrivals.rs` is the pattern: a
probe's rect mid-flight). The film shows it at once.
