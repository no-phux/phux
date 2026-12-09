# Phone navigation

How you get around the phone form: the top bar, the Sessions page, the
session switcher, the swipes between and away from them, and where each
page returns. The rest of the phone is in [Phux Rune on a phone](./MOBILE.md).

## Everyday controls

The terminal's top bar has Back to Sessions, the title, and **Pane actions**
(⋯). The compact bottom dock has tab chips and an add button; a split tab adds
a row with one chip per pane and + to split, and the phone shows one pane at a
time. Rename Tab on a tab of one pane names that pane too, so the header,
Sessions and the palette show it; an empty name restores the default. Pane
actions also offers **Choose pane** for split tabs, plus Close Pane, Close Tab and
Close Session with their existing confirmations.
Each Sessions heading has its own + for a pane in that session's folder; its
⋯ still offers rename, fold and close. New session stays in the bottom dock.
Floating chrome uses native UIKit Liquid Glass on iPhone, with opaque fallbacks
for accessibility contrast and transparency preferences. Session headings keep
their add and overflow actions inline as simple glyphs.

The iPhone opens on the canvas. Tap the terminal to type, or use **Show keyboard**
or **Show composer** in Pane actions. Dismissing the keyboard hides the
entire key bar. While typing, the arrow drag pad stays pinned by default.
It sends an arrow per 16 points dragged, up to three times as many when the
finger moves fast, and keeps sending while the finger rests at least two steps
out from where it landed (after a third of a second, faster the further out),
until it comes back within a step or lifts. Each batch of arrows ticks once.
Escape, Tab, modifiers, Control C, individual
arrows, Home/End, Page Up/Down, shell symbols and Paste live in the scrolling
middle. Field editing and accessibility-sized text move the pad into the strip
so no target is squeezed. The key bar uses flat glyphs with full-size touch
targets; the strip and drag pad keep Rune's scrolling and gesture ownership.

Swipe sideways on the canvas to move to a neighboring split. Swipe up or down
from the trailing edge to reach a vertical split; vertical swipes elsewhere
still scroll. The pane map fades in during the swipe and fades out on release
or cancellation. If there's no split in the direction of a sideways swipe, it
pages tabs or sessions. The leading-edge swipe still opens Sessions.

Settings → Terminal saves **Pin the arrow pad**, **Shell symbols in the key bar**
and **Navigation keys in the key bar**. Settings → Appearance saves **Always show
session actions** and **Session indicators** across phone and
desktop. Attention and current-pane marks never disappear with those options.
On the phone, Appearance → **Square corners** switches Phux’s controls,
cards, and sheets from continuous curves to square corners. Tap targets and
system sheets keep their usual geometry.
On macOS, **Liquid Glass** in Appearance controls the existing native material;
explicit configuration and accessibility preferences still take priority.

The terminal is the root. Sessions is its drawer from the left edge; every
other page is a sheet that rises from below. Each page leaves the way it
came, by its own control or a swipe, and returns to the page that opened
it.

Textboxes, including agent question editors, keep their own drags. A page
gesture admits one finger. Reconnects, foreground interruptions and a closed
or replaced page retire that stream, even when its release never arrives.
Settings keeps its navigation parent while the theme picker is open.

Pane actions keeps complete, wrapping action names at the requested text
size, each its command's palette name in sentence case. Sessions, Pane
actions, the Inbox and Settings share one page header
(`ui/phone/navigation/layer.rs`, `page_header`): the title on the page
margin and a round ✕ exactly where the terminal's ⋯ stands, so the control
that opened a page closes it. Pane actions has no second close under the
thumb; the ✕ and a swipe down take it back to the terminal.

At ordinary sizes the Sessions footer fits its label.
Settings uses the same inset column as Sessions, with compact rows and the
current category named in its header. Rows can grow to wrap larger text.

| Piece | Where |
| --- | --- |
| Top bar: back opens the searchable Sessions list, carrying the needs-you dot (and naming the count) while a pane other than the one on screen asks; tap the title to open the session switcher (Connections when there is no pane). Its subtitle names the session, the pane's state and, on iOS, the computer. The switcher leads with its title, then All sessions and its round ✕ at the trailing edge, as every sheet keeps its close. Its computer pill opens Connections: on iOS UIKit's sheet over the switcher, which waits under it. Swipe its terminal preview or use the arrows to browse: the card follows the finger one to one and pages as the terminal does (a third of the stage or a flick, with a detent as it crosses, a rubber band before the first and after the last session), the next card coming in from the side the last one left by; tap the preview or session name to switch; swipe it down to close. All sessions lowers the switcher as Sessions comes in from the left. Previewing reads one pane's screen without attaching, resizing, or typing into it. Close returns to the original terminal. One touch-target row: Sessions, a plain title, and ⋯ (terminal actions, What's new's unread dot) | `src/ui/phone/bars.rs`, `src/ui/phone/navigation/switcher.rs`, `src/desk/phone/switcher.rs` |
| Sessions: a dedicated scrollable browser with the current session and pane marked, pane/agent state and attention counts, empty sessions, search across session/pane/agent/folder names, and a named or one-tap new session. Search raises the keyboard when tapped; a 44-point Clear search control restores all results and keeps the editor ready for another query. Done (or a swipe left) closes it without clearing the filter or changing the terminal's keyboard choice: the next visit opens with the same search, where it was in the list; picking a row is done with the search. Opened with no search, it opens at its top, Connections and Needs you whole; only when the pane on screen would be wholly below the fold does it open on that pane's session instead, its card whole at the top (at the large text sizes, where search scrolls with the list, always at its top). Connections opens native connection setup on iOS, over Sessions; the desktop-hosted phone also browses other hosts' CLI-backed session summaries | `src/ui/phone/navigation.rs`, `src/desk/phone/navigation.rs` |
| Sessions is an inset grouped list. Needs you leads with every asking or unread-finished pane, each naming its session, including panes also listed in their session below. Tap the Needs you heading, or its Open Inbox disclosure, to answer in the Inbox, which comes back to Sessions on closing; assistive technology still reads the band's name as a heading. Tap anywhere on a session header to collapse or expand its panes. Empty sessions and search-result headers open the session directly. Quiet sessions share a disclosure that previews their names, and search shows matching panes regardless of folding. A session header's disclosure stands on the column the panes' checks share, as every heading's does, with + and ⋯ before it, and points open over a search's matches. Its ⋯, or a hold on it, opens Open, New pane, Fold, Rename and Close session; hold a pane for Open, New pane here and Close pane. iOS presents the system menu from the held row. A close that would ask shows its question over the target pane. Session headers show pane count, current status, working count, configured colour and attention count, with a visible New pane + by default. Pane titles sit above agent/state or folder detail, with a badged glyph, and a check on the current pane. At ordinary text sizes search stays fixed, Connections scrolls with the list, and New session has a dedicated footer below it, with native Liquid Glass on iOS. At large text sizes all of it scrolls, and the action is opaque. Focusing search hides Connections for keyboard room and editing the filter returns to the first result. The left-edge gesture brings up Sessions over a frosted terminal (opaque under Increased Contrast and Reduce Transparency). The navigator shows loading, empty-inventory and no-match messages as appropriate. Sessions and Pane actions have no accessory key bar; search Return finishes editing. Pane actions retain grouped cards, end the Inbox/Settings group with What's new, put Close Pane, Close Tab and Close Session last in the failure tone, and close from the page header's round ✕ or a swipe down. Inbox, Settings, What's new and the desktop-hosted Hosts sheet opened from a page come back to that page on closing, however they close; one that left for another pane (choosing any pane, including the Inbox's Return on an empty draft, cancels the return, even to the pane already on screen or one still loading), or gave way to another surface, does not. | `src/ui/phone/navigation.rs`, `src/ui/phone/navigation/menu.rs`, `src/mobile/host.rs` (`held_menu`, `menu_pick`), `ios/Sources/HeldMenu.swift`, `src/desk/phone/navigation.rs`, `src/desk/phone/runtime/navigation/` |
| Sideways thumb on the terminal, with no split in that direction: the page follows the finger one to one and pages to the neighbouring tab (a third of the stage, or a flick). Past the session's last or first tab it steps over into the next session in sidebar order, heavier on purpose: the page gives less than the finger travels, commits at half the stage (a flick a tab's length), and plays a firmer detent. The uncovered strip names where a lift goes in plain type, a tab by its name and a session under a Next or Previous session line, lit once lifting commits; the first and last sessions rubber-band. A drag that starts within 32 points of the left edge pulls Sessions in instead: the terminal frosts over in step with the finger while the list drifts in behind it, opening past 30% or on a flick, and fading back off when let go short. A light haptic detent marks each tab, session or drawer commit point on the native host | `src/desk/phone/swipe.rs`, `src/ui/spatial.rs`, `src/ui/phone/navigation.rs` |
| Pinch on the terminal (native host): the text follows the fingers live, scaled about where they landed and clipped to the stage, with nothing laid out or refit mid-gesture and a selection tick as each whole text size passes under them. On the lift the size steps once to the nearest whole point (within the Settings range), the terminal refits once, and the text springs from where the fingers left it to its new size; a cancelled pinch springs back with nothing changed | `src/desk/phone/pinch.rs`, `src/ui/spatial.rs`, `src/mobile/host.rs` (`pinch`), `ios/Sources/RuneView.swift` (`pinched`) |
| Every page comes and goes one way, by its control as by its swipe. Sessions drifts in from the left edge over its frost; Pane actions, the switcher, the Inbox, the palette, find and the sheets that rest on the bottom edge (What's new, rename, the desktop-hosted Hosts) rise whole and opaque from below on the drawer spring over a scrim that fades in, and lower again; Settings slides in from the trailing edge over the terminal it replaces, its categories slide in over the list, which drifts aside and dims, and come back out the same way. Every sheet wears one chrome: a grabber at its top centre while it can be pulled down, then a header row with its title on the page margin and its round ✕ on the other (native Liquid Glass on iOS). Under Reduce Motion each lands at once, with only a short fade. A swipe left takes Sessions back to its edge, a swipe down lowers any sheet (a bottom sheet commits at 30% of its own height), and a swipe in from the left edge takes Settings back a level: it slides the open level off the list under it, whole, and only takes Settings itself from its top level. The page follows the finger one to one through live values (no rebuild or layout while it moves) and commits as the terminal's swipe does: past 30% of the way, or on a flick, with a detent as it crosses; let go short, it springs home on the drawer spring at the speed the finger had it; under Reduce Motion it lands home, or leaves, at once. A drawer or a level fades as it goes, Sessions ahead of its frost, which clears after it so the list never shows over a crisp terminal; a sheet slides whole and opaque both ways, fading only over its last sliver off the screen, clipped above the key bar; a Settings level likewise goes back out whole. The Inbox carries a sheet's grabber at its top. The native host's touches reach the swipe first, as a system gesture recogniser sees them: a tap or a hold within the slop is still the row's, the first movement on any other axis is Rune's scrolling, a list scrolled from its top keeps a downward drag, and no swipe starts on a search or reply field. Each closes as its own control does | `src/desk/phone/dismiss.rs`, `src/mobile/host.rs` (`touch`), `src/ui/phone.rs` (`swipeable`), `src/ui/phone/motion.rs`, `src/ui/phone/sheet.rs` |
