# phux on iPhone

[Pair a computer](./docs/connect.md) · [Find it with Tailscale](./docs/connect.md#find-with-tailscale) · [Phone controls](../MOBILE.md)

## Build and test

- [Build the app](./docs/build.md), [install it directly](./docs/build.md#direct-installation-without-testflight) or [schedule updates](./docs/build.md#scheduled-phone-updates).
- Check [what the simulator verifies](./docs/qualification.md) and [what needs a device](../MOBILE_GAPS.md#iphone).
- [Diagnose a connection](./connection-diagnostics.md).

## The native client

`Hand*.swift` hosts [`blood/phone`](../../../blood/phone), the desktop's own
state and drawing in Blood, with every paired computer. It opens when **New
session view (preview)** is on in the app's page of iOS Settings. Rune's
views, the full workspace, open from it, and by themselves for a card,
dictation, the demo and a phux from before 2.0. **Change computer** there
goes back. [What it lacks](../../../blood/phone/README.md).

## Input ownership

UIKit handles the keyboard, safe areas and display timing. Rune draws the
phone interface on a Metal surface. `UITextInput` routes edits by focus:

```text
System keyboard
  ├─ Pane       → commit text to the running program
  ├─ App field  → edit the matching TextEdit revision
  └─ ACP editor → keep the draft, even when the field closes
```

**Panes.** Dictation and marked text stay local until committed. Paste still
requires the usual confirmation. Ctrl, Alt and Shift on the key bar apply
to the next keystroke. The spacebar trackpad sends arrow keys by distance.
If a third-party keyboard moves the caret between its two sentinels, the
app sends one arrow per character and resets the caret.

**Fields.** Each edit identifies a field, revision and UTF-16 selection.
Reject stale edits and selections that split a surrogate pair. An unknown
or inactive field must never route input to a pane. Return invokes the
field's normal action. Tap **Done** to dismiss the keyboard and tap the
field to resume.

**ACP editors.** The key bar stays above the sheet. A focused or held
editor blocks input to the pane behind it. Removing the field clears focus
and uncommitted composition while preserving the draft.

## Native menus

A long press creates a request tied to the original row, source and offered
actions. Swift passes the request through the C bridge. UIKit can report
dismissal before selection. Keep at most one pending response for that
request and consume it once. Dismissal alone never triggers an action.

Invalidate the request on another hold, navigation, a source change,
reconnect or deactivation. Swift tests cover both callback orders, duplicate
responses and callbacks during dismissal. Test gestures on a physical phone.
