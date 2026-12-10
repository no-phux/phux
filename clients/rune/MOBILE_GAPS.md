# Phux Rune on a phone: stand-ins and next steps

What the [phone build](./MOBILE.md) still stands in for, and what replaces it.

## Stand-ins and what replaces them

| Stand-in | Waits for, upstream | Then |
| --- | --- | --- |
| The drawn keyboard in desktop `--phone` | Native UIKit host already replaces it on iOS | Keep it for desktop phone qualification; qualify real OS keyboard/CJK/dictation on devices before claiming them |
| Liquid Glass reaches the floating symbol buttons, New tab, Done and the dock as UIKit buttons over the Metal layer, and the long-press menu as the system's own. The accessory key bar, drag pad, pane map, tab pills, page headers and sheets stay Rune-drawn (the Sessions drawer is Rune's frosted glass, the rest opaque) (their touch ownership or content is Rune's); a UIKit control follows Rune's drawn frame, so it can trail a moving Rune surface by up to a frame during a transition. The desktop-hosted phone draws the dock opaque over the drawer's frosted glass, the phone's one blur | Rune's native UIKit material support (`SystemMaterial::Glass` is macOS-only today) | Glass under Rune-owned surfaces without a UIKit view per control |
| Fixed status/home insets and keyboard height in desktop `--phone` | Already replaced by UIKit layout guides in the native iOS host | Keep desktop snapshots deterministic; qualify rotation, floating keyboards and physical-device safe areas |
| Ad-hoc device updates do not qualify physical-device input/GPU behavior or TestFlight distribution; Android remains a desktop preview | Physical-device qualification and App Store distribution; an Android activity/lifecycle host | Qualify the installed signed build before a TestFlight lane; Android is a separate host project |
| First-finger presses and drags; extra fingers are ignored. The terminal owns its selection/program hold policy and times it from the app clock. A lift's speed is a least-squares fit over the touches' own host stamps (UIKit's coalesced samples included), since a drag carries no time; a scroll or its coast keeps the display link running so each step lands on a vsync. The page, the Sessions drawer and the pane canvas follow a finger through live values without rebuilding the view, and a lift hands its speed to the spring that takes over (a page sliding on or home, the drawer, the canvas, the switcher card, a sheet let go short; a swiped-away sheet still leaves on its own exit); scrollback's top stretches like a rubber band and a coast into it bounces. Pane navigation keeps a dedicated handle so it never steals a terminal drag; sideways drags page sessions and the left edge pulls the Sessions drawer | Multi-touch gesture arbitration | Two fingers for panes (the native host already scrolls what is under the pointer by trackpad or wheel, without a coast, and pinches for text size through UIKit: the text follows the fingers live and its size steps once on the lift) |
| Haptics go through Rune's `Tx::haptic` (a hold, a copy, a swipe's commit detent, each arrow-pad batch, a latch, a switcher step and each size a pinch passes) and play on the native host's prepared, view-bound generators; nothing upstream is missing | Physical-device qualification: the simulator plays no haptics | Qualify the feel and timing on a device |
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
