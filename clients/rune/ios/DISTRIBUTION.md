# Building the iOS host under another identity

Defaults are this host's own identity (`sh.phux.rune.ios`, "Phux", `phux-rune://`,
the app crate's version). A distributor passes its own; phux-mobile builds its App
Store app this way:

```sh
cargo xtask ios build --target device --release --out /absolute/scratch/ios-device \
  --bundle-id dev.phux.mobile --display-name phux --url-scheme phux --url-scheme phux-rune \
  --version 0.5.0 --build-number 812
```

The app accepts pairing links only on the schemes its bundle declares, and `ios
qualify` qualifies whichever bundle identifier its `Info.plist` names. Every bundle
carries its privacy manifest (`Tailnet/PrivacyInfo.xcprivacy`, copied to the root)
and declares `ITSAppUsesNonExemptEncryption` false, since only the OS's TLS and QUIC
are used, so store uploads need no per-build export-compliance answer.

## Universal pairing links

A custom scheme is anyone's to register, so another app could receive a
`phux://connect` enrollment ticket. `--associated-domain applinks:phux.sh` (repeat
for several) records the domains in `Info.plist` as `PhuxAssociatedDomains`; the
distributor signs them as `com.apple.developer.associated-domains`, which its
profile must grant. `https://phux.sh/connect?…` then opens the app itself, and
`App.swift` takes it through the same import and confirmation as a scheme link; it
opens no other web link.

## Widgets and the Lock Screen card

`--app-group group.dev.phux.mobile` also builds `PlugIns/PhuxWidgets.appex`
(`xtask/src/ios/build/app.rs`, `xtask/src/ios/build/steps.rs`): the Live Activity
(Lock Screen card and Dynamic Island) and the agents widget. The extension's bundle
identifier is the app's plus `.agentstatus`; give it its own profile with the same
App Group and sign it before the app. Without the option there is no extension and
no card.

The card mirrors Rune's `Presence` (`src/desk/presence.rs`) — counts, then up to
three panes by name, agent and session — and an agent's question never leaves the
app. `--live-gateway` adds closed-app push updates (`ios/Sources/LivePush.swift`);
otherwise the card says "as of" when it was taken. A tap opens `phux://pane/@N` or
`phux://inbox` in the app itself.
