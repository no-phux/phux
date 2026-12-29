# phux on a phone

The state and the drawing of the [desktop app](../desktop/README.md), laid out
for one hand, behind the C interface of `phone.blood`. The phone's own app
gives it touches, keys, sizes, time and connections, and carries out what
`edge.blood` orders. On the iPhone that is
[`Hand*.swift`](../../clients/rune/ios/README.md).

The desktop and iPhone use the same session sidebar, pane headers, dividers
and terminal drawing. The phone reserves space for Back, More and the keyboard.
Below 640 points wide or 240 points high in the remaining space, it shows
the focused pane and preserves the split tree. Opening the session drawer
blocks input to the workspace underneath.

Run `bun tools/main.ts desk run blood/desktop/scripts/hand-resize.desk` with
`PHUX` set to a phux 2 binary to exercise folding, typing and reopening.
The [Android app](../../clients/rune/android) uses the Blood web client
and does not yet share this desktop layout.

Build the library on a Mac with Xcode:

```sh
bun tools/src/blood/phone.ts ios-sim-arm64 "$PWD/target/phone/simulator" phone
```

## Missing

The phone opens here by default. Work still to do:

- approvals
- the system's text size
- signing in to a computer over ssh
- ports of another computer
- actions of plugins, and Lua
- screenshots, and picking photos and files
- agents' dedicated screens
