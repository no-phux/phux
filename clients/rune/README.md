# The phux phone client

The iPhone and Android apps' interface, drawn with
[Rune](https://github.com/anomalyco/rune). They show the same sessions you
use in a terminal: see [phux on a phone](./MOBILE.md) for pairing and
controls, and [what is missing](./MOBILE_GAPS.md). The
[desktop app](../../docs/install.md#desktop-app) is a separate program
([blood/desktop](../../blood/desktop)).

- [iOS app](./ios/README.md): UIKit input, safe areas and Metal around this
  crate, through [the bridge](./ios/bridge).
- [Android library](./android): the same interface on Android.
- `phux-rune --phone` shows the phone's interface on a computer, to look at a
  change without a device.

## Develop

[DEVELOP.md](./DEVELOP.md) covers running against a dev server, headless
tooling and checks.
