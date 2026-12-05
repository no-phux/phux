# Keystroke latency

Rune writes its hops into the server's keystroke-echo trace
(`PHUX_ECHO_HOPS=FILE`, `pid TAB hop TAB unix_nanos`):

- `stdin`: the key event arrives.
- `send`: successful input admission, while the runtime's control lock
  still keeps that input from the outbound driver. Broadcast does not
  duplicate this hop; refused input and navigation record none.
- `client_recv`: the socket pump accepts a nonempty transport batch,
  before applying it or exposing its publications.
- `build`: the focused pane builds a frame whose output sequence differs
  from its last build.
- `stdout`: the first frame showing it is drawn (after present in a
  window, after submit headless).

A response's server hops fall between `send` and `client_recv`.
Receipt is batch-level, not correlated to a terminal or sequence: control-only
batches count too, and a receipt alone is not evidence of terminal output.
Embedded feeds and window wakes do not record socket receipt. Wakes can be
coalesced or arrive after a publication has already been acquired and built.
The TUI keeps its separate pre-apply socket receive hop; it does not use
the native runtime pump.

`PHUX_ECHO_FAST=0` turns off the server's fast paths and the echo wait,
for a before/after with one build.

A key runs inside a frame that Rune presents, so an echo that lands after
it waits for the display's next opportunity, a refresh or more. The key's
frame therefore holds up to 4 ms for the view's next publication, woken by
the runtime's publish rather than polling (`desk/input/echo.rs`,
`TerminalPublication::wait_past`), and a local server's echo draws in that
same frame.

To reproduce the historical key-to-present and key-to-pixels measurements,
see the [archived driver](https://github.com/no-phux/phux/tree/6fdf1590f588619035514a3626febdc7b98a4aef/clients/rune/bench).
