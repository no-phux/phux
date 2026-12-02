# Visual review

How a Rune change shows it improved a real task, not just kept its pixels.
[END_STATE](./END_STATE.md) says where every change is headed.

```sh
bash clients/rune/scripts/visual-review.sh /absolute/fresh/before
# implement and test, then:
bash clients/rune/scripts/visual-review.sh /absolute/fresh/after
```

The runner renders the maintained gallery through the real Rune
`Runtime<Desk>`/GPU exporters and writes PNGs, element/accessibility trees,
`manifest.json`, `index.html` and a `judgments.md` to fill in. It refuses an
existing output or one inside the Git worktree, and fails on any missing,
malformed or mis-sized case. `required_inventory()` in
`scripts/visual_review.py` is the matrix: add a case there and to the nearest
exporter when a flow lacks one. Behavior (focus, hit bounds, input ownership,
drafts) is asserted by the Rust tests beside each exporter.

Shared phone notice layout has supplementary frames outside the gallery:
`RUNE_TOAST_SNAP=/absolute/fresh/dir cargo test --locked --lib phone_offer_visual_review_frames`.

## Judging

Tests establish behavior and geometry, not an aesthetic score. Look at the
images and say whether the task got easier. Fix real friction, not arbitrary
cosmetics; no new framework, AI dependency or scoring system.

| Category | Questions for before/after judgment |
| --- | --- |
| Alignment and spacing | Are related items aligned/grouped with consistent, economical margins? |
| Hierarchy and readability | Are the next action, names and status clear without decoding icons/chords? |
| Density and responsive layout | Do long names, wrapping, scrolling and the last row work at small sizes? |
| Navigation and discoverability | Can users find actions, orient themselves and leave without losing work? |
| Input and touch ergonomics | Are phone targets at least 44×44 logical points, separated and reachable? Is input ownership correct? |
| Feedback, empty/error/loading | Are state and next safe action clear without raw errors or secrets? |
| Motion and perceived responsiveness | Is response immediate without jumps/stale frames, including reduced motion? |
| Accessibility and contrast | Are names, roles, focus and contrast clear in both themes, without colour-only status? |

Preserve the command palette, terminal input ownership, literal pane
arrangement, native safe areas and production isolation. Headless frames are
not UIKit, IME, VoiceOver or physical-device proof, and this gallery never
replaces `just rune-check`, packaged or native qualification.
