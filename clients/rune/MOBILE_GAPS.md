# Phux Rune on a phone: stand-ins and next steps

What the [phone build](./MOBILE.md) still stands in for, and what replaces it.

## Stand-ins and what replaces them

| Stand-in | Waits for, upstream | Then |
| --- | --- | --- |
| Liquid Glass reaches floating symbol buttons, New tab, Done, the dock, and long-press menus via UIKit overlays; Rune-drawn surfaces stay opaque/frosted and UIKit overlays can trail a moving Rune surface by up to a frame | Rune's native UIKit material support (`SystemMaterial::Glass` is macOS-only today) | Glass under Rune-owned surfaces without a UIKit view per control |
| Ad-hoc device updates do not qualify physical-device input/GPU/haptics/keyboard behavior or TestFlight distribution | Physical-device qualification and App Store distribution | Qualify the installed signed build (keyboard/CJK/dictation, rotation, safe areas, haptics) before a TestFlight lane |
| Android's local network access (`ACCESS_LOCAL_NETWORK`, enforced for target 37) is declared but granted from the app's settings: a computer at a private LAN address is unreachable until it is | A runtime permission request in Rune's Android host | Ask for it before the first dial to a private address |
| Android's device key is software P-256 under Keystore-wrapped credentials, not Keystore-resident | A Keystore signing key in Rune's credentials | Sign the client certificate in the Keystore |
| Android has no Paste menu on a hold's lift (the key bar's Paste stands in) and no swipe-to-dismiss for pages; status bar icons stay light on a light ground | An Android edit-menu and system-bar appearance seam in Rune's host | The iOS behaviors on Android |
| First-finger presses and drags; extra fingers are ignored (trackpad/wheel scroll and UIKit pinch zoom work natively) | Multi-touch gesture arbitration | Two fingers for panes |
| No image copy to the clipboard (text copy, paste, attachments and links go through the native host) | App/platform adapters over upstream's runtime | Service it through UIKit |

Upstream `99121250` supplies the touch-ownership seam that was missing in
`740ecbc9`: terminal and dedicated drag surfaces opt out of automatic long
press through `touch_drags_at_once`. Runtime-clock regressions cover stationary,
dragged and Shift-local holds, program-button releases, held navigation and
pad cancellation. The terminal's hold remains selection, not a context menu.

## Next, no upstream needed

| Piece | Today |
| --- | --- |
| Phone machine sheet | The desktop's, narrowed to touch-sized rows and controls; a phone-native grouped presentation is still to come |
| VoiceOver on a device | `RuneView.accessibilityElements` reads Rune's tree after each drawn frame (`ios/Sources/RuneAccessibility.swift`): every row, sheet, tab and the terminal is an element with Rune's name, value, traits and frame, a Liquid Glass control keeps its UIKit button in the tree's reading order, and a reader's activation, increment, rotor actions (Rename tab, Close tab, a row's menu, folding), three-finger scrolls, sideways page swipes and the two-finger scrub go back to Rune by key (`src/mobile/accessibility.rs`). New screens and layouts post their notifications. Simulator qualification walks Sessions, activates a row and reads the terminal and the Inbox (`rune-reader.json`); a physical-device pass with VoiceOver, Switch Control and Voice Control is still to come |
