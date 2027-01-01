# Developing the phone client

| Part | Holds |
| --- | --- |
| [`ios`](./ios/README.md) | the iPhone app: native input, pairing, notifications, and the bridge to the client runtime |
| [`android`](./android/README.md) | the Android app and its library |
| [`blood/phone`](../../blood/phone) | the view that the iPhone app draws |
| `xtask` | `cargo xtask ios` and `cargo xtask android`: build, sign and check the apps |

This folder has a Cargo workspace and lockfile of its own. The version of both
apps is `workspace.package.version` in `Cargo.toml`.

`just rune-check` lints and tests the apps' Rust and the build tool, and
`just rune-deny` checks the lockfile. CI runs both, builds the iPhone app and
uses it on a simulator. See [the phone page](./MOBILE.md#screen-readers-on-iphone) for what
still needs hardware.
