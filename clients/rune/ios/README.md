# The phux app on iOS

UIKit owns the scene, safe-area/keyboard layout guides, display link,
system text input and Keychain. Upstream Rune's `embed::LayerHost` owns the
Metal surface and the existing Phux `Desk`/phone view. There is no framework
fork, duplicate terminal renderer, winit mobile loop or desktop CLI bootstrap.

For native held-menu callback ownership, see [Native menus](./NATIVE_MENUS.md).

## Contents

- [Build and qualify](./docs/build.md): toolchain, simulator and device builds,
  [direct installation without TestFlight](./docs/build.md#direct-installation-without-testflight)
  and [scheduled phone updates](./docs/build.md#scheduled-phone-updates).
- [Native qualification](./docs/qualification.md): what `cargo xtask ios qualify`
  proves on an owned simulator, and its evidence boundary.
- [Connect](./docs/connect.md): pairing by QR or link, saved computers,
  [Find with Tailscale](./docs/connect.md#find-with-tailscale), enrollment and
  credential storage.
- [Input ownership](#input-ownership): native input and remaining work.

## Input ownership

See [Native input](./NATIVE_INPUT.md) for editor ownership and accessory keys.

Remaining qualification/integration is tracked in Beads: provisioned device
and TestFlight, OS-driven keyboard/IME tests, physical-camera recognition and
real-device Tailscale sign-in/SSH qualification,
on-device VoiceOver, file/image clipboard, physical-device haptics,
hardware-keyboard repeat, landscape and Android. See [MOBILE.md](../MOBILE.md) for the desktop/native distinction.
