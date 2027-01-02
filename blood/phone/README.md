# phux on a phone

The state and the drawing of the [desktop app](../desktop/README.md), laid out
for one hand, behind the C interface of `phone.blood`. The phone's own app
gives it touches, keys, sizes, time and connections, and carries out what
`edge.blood` orders. On the iPhone that is
[`Hand*.swift`](../../clients/rune/ios/README.md).

The desktop, iPhone and Android preview use the same session sidebar, pane headers, dividers
and terminal drawing. The phone reserves space for the keyboard and system bars.
Below 600 usable points wide or 240 points high in the pane body, it shows
the focused pane and preserves the split tree. A pair needs 480 points of
body width, and nested splits need 960. Swipe the title to step through
folded panes or, on a single-pane phone tab, through tabs. Tap the terminal
or the focused pane's keyboard button on phone or Duo. To hide the keyboard,
tap the rightmost button in the strip above the keys.
The paperclip above the keys, and More → Attach Photo or File, open the system's
picker. What is picked is sent to the computer of the pane, and its path there is typed.
More keeps split actions within reach. Pane Options contains Rename, Mute,
Copy Address and Close. In New Session, enter a name and press Return or
Create. Options shows the folder, command and computer.
Sessions uses the whole compact screen. Tap a session name to resume it.
Tap its miniature to choose a tab or an individual pane. Inside a folded
split, hold the title to see each pane's position, or tap More → Switch Pane.
The previous terminal stays cached without receiving input or drawing
behind the list.

On a slow connection the focused pane’s second header line shows **Checking
link…** while the app checks a connection after resume, or **Sending keys…**
while it waits for the computer to acknowledge input. These appear after
400 ms when the header has room. On a computer that answers probes, 12 seconds
of complete silence with input outstanding triggers a reconnect. Incoming
traffic gives the connection more time. The app never resends unconfirmed
keystrokes: check the pane before repeating a command.

On iOS and native Android, swipe right from the left edge to open Sessions, then swipe left
on the list to return. A right swipe backs out of a menu one level at a
time. Android's Back takes the same steps, and leaves for the computers
from Sessions. Swipe across the focused terminal to step through folded panes or
compact tabs, also when a program handles the mouse: it gets taps and
vertical scrolling, and no sideways movement.

With a keyboard of its own, the iPhone has the shortcuts of a Mac, and native
Android those of Linux with Linux's names on the Keys page: Android keeps
every key with Meta for itself.

In a full-screen terminal app that handles the mouse, drag one row for
the first wheel click, then three rows per click. Reversing direction
starts fresh. A flick adds at most two clicks after lift. In a pager
that uses arrow keys for scrolling, lifting your finger stops sending
keys immediately. Ordinary terminal scrollback keeps its smooth glide.

Run `bun tools/main.ts desk run blood/desktop/scripts/hand-resize.desk` with
`PHUX` set to a phux 2 binary to exercise folding, typing and reopening.
The [Android app](../../clients/rune/android) offers this layout as **Native
Blood workspace (preview)** on arm64 API 28+ with Vulkan 1.1. BloodView
drives the same `phone` exports through its Android host on a render thread.
The bundled Blood web client stays available on both supported ABIs.

## Goal: one mobile workspace in Blood

Ship the same session list, panes, split tree, selection and commands on native
iOS and Android surfaces. Keep the workspace alive across folds, rotation and
keyboard changes. Choose the layout from usable space. Keep the host responsible
for rendering, system input, accessibility, credentials and lifecycle. A feature
that changes how the workspace behaves belongs in shared Blood.

Track work in the fleet thread `phone-in-blood`. Close each item with a commit
and reproducible evidence. The Android WebView does not exercise this workspace.

- [ ] Prove the same session list on both hosts. Separate `ui.ios.Surface`
  from the shared loop. Try `ui.android` in an Activity with an arm64 `cdylib`.
  Verify text, tap, input method, resize, reconnect and state restoration.
  Keep Android API 26 and x86_64 support until a tested replacement exists;
  the current Blood Android host requires API 28.
- [ ] Make the local preview repeatable. Replay the same workspace at compact,
  folded and expanded sizes, with and without the keyboard. Save pictures and
  measure warm edit-to-picture time. Verify on both native hosts.
- [x] Give one layout plan ownership of visible panes, sidebar and dividers.
  Use its geometry for drawing, input, accessibility and terminal sizing.
  Show a full-screen switcher on narrow screens and a collapsible sidebar when
  it fits. Preserve the selected pane and prevent typing through the switcher.
- [ ] Show usable splits together, with touch resizing and tap to focus.
  Provide an overview and focused pane when space runs out. Test nested splits,
  selection, scrolling and keyboard transitions without changing the split tree.
- [ ] Gate changes with Blood lint, type checks, shared tests, desktop and
  mobile replays, native host builds and device journeys. Check frame cost,
  large text, screen readers, reduced motion and 44-point minimum touch targets.
- [ ] Replace each remaining Rune path only after its behavior and upgrade
  journey pass on both platforms. Preserve saved computers, credentials,
  settings and existing sessions. Verify rollback before changing defaults.

For fast UI work, run from the repository root with a local 2.0 phux binary:

```sh
bun tools/main.ts desk live --preview duo
# For a compact window use --preview phone. For a repeatable check:
PHUX="$(command -v phux)" bun tools/main.ts desk run --out blood/.work/desk/scripts \
  blood/desktop/scripts/hand-resize.desk blood/desktop/scripts/hand-switch.desk
```

The preview rebuilds and reopens a Mac window with simulated safe areas.
Below 600 usable points, tap the list icon for Sessions and swipe the pane
title to switch panes. On a wide screen, drag titles to move panes and drag
divider grips to resize them. Tap a folded title for the pane picker or
an ordinary title for the pane menu.

The replays use isolated servers. They check filter focus in both layouts,
rearrange a live split, fold and reopen three shells, and check which shell
receives input after switching sessions. Pictures go to
`blood/.work/desk/scripts/hand-resize/`. Use the [iOS qualification
instructions](../../clients/rune/ios/docs/build.md) to verify the platform host.

Build the library on a Mac with Xcode:

```sh
bun tools/src/blood/phone.ts ios-sim-arm64 "$PWD/target/phone/simulator" phone
```

## Missing

The phone opens here by default. Work still to do:

- the system's text size
- signing in to a computer over ssh
- ports of another computer
- actions of plugins, and Lua
- agents' dedicated screens
