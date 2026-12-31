# phux on iPhone

[Pair a computer](./docs/connect.md) · [Find it with Tailscale](./docs/connect.md#find-with-tailscale) · [Build](./docs/build.md) · [Simulator checks](./docs/qualification.md)

Pair a computer running phux 2. Tap a session to open it and tap the pane to
type. Swipe to scroll. Hold a word to select it, then tap Copy. Use the back
arrow or swipe from the left edge to return to sessions. The globe in the
session list opens pairing. A 1.x computer needs an upgrade; its saved
credentials stay in the Keychain.

[`blood/phone`](../../../blood/phone) runs the session loop and draws the
workspace with the desktop app's Blood components. `HandSurface` presents
one Metal layer. UIKit handles safe areas, gestures, accessibility, pairing
and the system keyboard. `PhoneInput` keeps marked text local until commit.
The Korean keyboard marks none and writes a syllable anew for each letter, so `TypedHangul`
sends what changed as Backspaces and text. With Command or Control, a key of a hardware keyboard
without Latin letters goes by its place (`KeyPlace`).
The Rust bridge handles identity, enrollment and authenticated transport.

The package, bundle and Keychain identifiers keep their original names so
updates reach existing installations. There is no session-view preference.

See [connection diagnostics](./connection-diagnostics.md) and
[phone limitations](../../../blood/phone/README.md).
