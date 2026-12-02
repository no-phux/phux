# Terminal Find review

`terminal_find_visual_review_frames` uses the actual integrated application and
terminal search engine. Keep empty, matching, no-match and attempted Close find
focus states at both phone widths, native full and keyboard-reduced viewports,
standard and AX5 text, light/dark and true 2× scale. Include the attempted
Clear search focus in the no-match state; the baseline has no such action.
Keep desktop/minimum and 140% interface zoom as surrounding nonregression evidence.

Compare the readable query width, the complete match count, older/newer targets
and Done above the accessory. With no matches, Clear replaces the navigation
pill in the same slot: the query and terminal keep exactly the same geometry.
Clearing cancels composition, frees search anchors and returns focus to the
editor without closing Find or changing the terminal keyboard preference.
Matching queries keep Older/Newer; Return can still refresh new terminal output.
Before a query, Older/Newer stay in place but use disabled ink and accessibility
state. Tab skips them; tapping their painted area must retain the editor's
focus and never reach the terminal. Typing a query restores navigation without
resizing the controls. Desktop nonempty searches still permit arrow-button
refresh after new output, including a previous miss.
The phone query occupies its own full-width row; controls retain 44-point targets
below it. This deliberately spends one extra
row while Find is open, not while using the terminal normally. Report the cost
in visible terminal space. The chrome retains its existing grid-capped type
policy; these captures do not claim uncapped AX5 typography beside the grid.

Check focus in the tree as well as pixels. The baseline may reject attempted
focus on the formerly pointer-only Done; do not label that image keyboard
approval. With matches, real Tab must reach older, newer and Done in order, with whole targets
and visible rings. Space activates the focused button; Return follows Rune's
native button convention and must not type into the terminal. Escape closes
Find from the editor or toolbar.

Exercise touch stepping without blurring the query, cancelled Done, touch and
accessibility dismissal, unchanged keyboard preference, pane and arrangement.
Typing, paste, drawn keys and stale native text must not reach the terminal
while a toolbar control owns focus. A toolbar button is not a native editor.
Exercise Clear through touch, Tab/Space and accessibility, plus cancelled presses,
covering modals and rejection of stale native edits after clearing.
Keep actual native target/token/revision validation intact.

The old/new live-server pair opens Find and searches two seeded matches on
1100×720 desktop and 393×852 phone. For recovery, use the same unmatched query
before/after. Witness attachment before input, validate the real query/count
and check no query escaped into the PTY. These headless Runtime
and live captures are not UIKit keyboard, VoiceOver or physical-device proof.
