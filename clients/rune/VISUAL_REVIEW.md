# Visual review

How a Rune change shows it improved a real task, not just kept its pixels.
Target feel: calm, native Mac/iOS ergonomics — nested radii, inset separators,
no solid red blocks, no log-line copy, and phone controls at least 44×44 pt.
Judge against a real live build whenever possible, not gallery frames alone.

```sh
just rune-review /absolute/fresh/before
# implement and test, then:
just rune-review /absolute/fresh/after
```

The recipe claims the fresh directory, paints every review frame with the
same run as `just rune-snap` (each `*_visual_review_frames` test, through
the real Rune `Runtime<Desk>`/GPU exporters), then packages the reviewed
families (inbox, settings, navigation, palette, resources, terminal): PNGs,
element/accessibility trees, `manifest.json`, `index.html` and a
`judgments.md` to fill in. It refuses an existing output or one inside the
Git worktree, and fails on any missing, malformed or mis-sized case. The
packager is `src/test_support/review/`, and `review/inventory.rs` is the
matrix: add a case there and to the nearest exporter when a flow lacks one.
`cargo test` checks that every case names a real exporter. Behavior (focus,
hit bounds, input ownership, drafts) is asserted by the Rust tests beside
each exporter.

The `terminal` family is the grid itself (`src/grid/review.rs`): VT torture
screens (box drawing, Powerline seams, blocks and mosaics, underline styles,
scripts and fallback, the 256 colours, each cursor shape) in the house dark
and light themes and Nord, at 1x and 2x. `just rune-snap DIR terminal_rendering` paints
only it; judge a rendering change by its before/after frames there.

Families outside the package (gallery, onboarding, toast, composer, …) are
in the same output directory, unpackaged: shared phone notice layout, for
one, is `toast/`.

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
