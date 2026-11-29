# Composer visual review

This is the selected-flow matrix for the [visual review policy](./VISUAL_REVIEW.md).

Native-sized composer cases retain empty, edited, pending, unconfirmed and
acknowledged drafts, both phone widths, full and keyboard-reduced viewports,
standard/AX5 text, light/dark and real 2×. The pending indicator must differ from
an idle disabled Send without changing its complete target, field focus or
draft. It is decorative; the button retains its Sending draft name. A new edit
must survive an older receipt. Use the actual terminal theme setter as well as
the app-format blend and a retained renderer: theme metadata alone does not
make a dark terminal light, and recreated renderers lose uploaded glyphs.
This Runtime fixture is not UIKit, transport-delivery or physical-device proof.

Unconfirmed-send cases also retain bottom-scrolled feedback and real keyboard
focus on Dismiss. The whole phone notice, including its actions, scrolls inside
the stage above the composer. Compare the complete ending, initial error mark,
and fully revealed action targets without reducing the requested text size.
New notices start at their own beginning; repeating the same notice keeps its
reading position. Background scrolling preserves editing, while action buttons
retain their existing explicit control-focus behavior.

When changing shared phone notice layout, also run
`RUNE_TOAST_SNAP=/absolute/fresh/directory cargo test --locked --lib phone_offer_visual_review_frames`
from `clients/rune`. These supplementary Runtime frames cover an actual offer
label at both text sizes, every phone viewport above, and top/bottom/focused
states. They do not invoke the offered upgrade or qualify its transport.
