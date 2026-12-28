---
group: internals
order: 5
---

# Design language

The contract every phux client (desktop, terminal, mobile, website) follows
for colour, type, status and artwork. Values live in the tokens and brand
bundle; none are restated here.

## Desktop spacing and borders

Use the point sizes in `blood/desktop/base/scale.blood` for both drawing and deciding how much fits.

- Use `TIGHT` inside a group, including the inset around a selected settings row. Use `AROUND` between
  groups, around list panels and at menu edges. Two adjacent Glass frames share one gutter.
- Align titles, field labels and notes to `PAD` inside the list panel. A suggestion starts under the value
  it completes. Leave `SECTION` between sections and `ASKS` around a confirmation.
- Use `RULE` with `look.edge` for a raised surface, `look.line` for interior boundaries and `look.accent`
  for the field or waiting card that receives the keyboard. Keep border width stable across focus changes.
  Take radii from the finish, including inline code and checkboxes.
- Reserve `HINT_H` before fitting rows. Keep the primary action visible when space runs short. A status and its
  title share one row; give the title the remaining width. Keep the full accessible name.

Check `settings.desk` at 420×400, `sidebar.desk` and `new.desk` for alignment, `waiting.desk` for keyboard
actions, and `glass.desk` for nested splits. Check the compact sidebar at 159, 160 and 181 points in the list tests.

## Desktop drag feedback

Press a tab to highlight it. A click selects it on release. Drag within the sidebar to move it
past a sibling; the line shows where it will land. Drag into the workspace and release when
the label says **New window** to take the whole tab with you. A single-pane tab can also dock
in the highlighted half of another pane by dropping near its edge. Drag a pane by its name
to move just that pane. The same window commands remain available in Find.

## Tokens

Sources are in `crates/phux-design/tokens/src`: house look, solver
constants, theme catalog, variants, status ladder, vocabulary, identity
colours, the closed schema and `version.txt`. `tools/src/design` fits, solves
and verifies them and writes every export.

```sh
just design-gen                                  # regenerate exports
bun tools/main.ts design-gen --check             # CI: refuse stale or hand-edited exports
bun tools/main.ts design-gen --suggest           # least move that clears a failing floor
```

Never edit a generated file. A missing role is a schema change, not a local
colour. Bump `version.txt` when exports change.

## House look and derived themes

The house look and variants must pass the contrast floors in both modes, or
the generator writes nothing. With no theme picked, a client draws the house
look in the system appearance.

A picked theme is derived: `phux_design::derive` turns its terminal palette
into every role, keeping the ground and moving each ink only as far as
needed to read on every surface it can land on. A derived theme that still
misses a floor ships anyway; the person chose it.

The solver exists in TypeScript (generator) and Rust (`phux-design`), and
both must match the golden vectors exactly. Luminance uses the shipped table,
never `pow`, in IEEE-754 binary64 without fused multiply-add.
`crates/phux-design/tests/vectors.rs` checks the Rust port against
`tokens/derive-vectors.subset.json`. Rune, on phones too, calls the
Rust solver.

## Rules

- Clients name roles, never colours.
- Colour means state or identity: accent marks focus and primary action,
  tones mark agent state, host and session colours mark identity.
- Text is never dimmed with opacity; `faint` never sits on a wash.
- One accent fill per view: the primary action. `press` replaces `hover`.
  Search, diff and syntax never borrow a status tone.
- Status is colour, word and mark together, so it reads in monochrome.
  `phux_design::tone_of` maps pane facts to status; `phux_design::word` and
  `plural` give its words. GUI clients use icons; the TUI and CLI use glyphs,
  or the ASCII column in a CJK or non-UTF-8 locale.
- Focus is never a status mark: the TUI sidebar marks the active tab `›`
  (`>` in ASCII). A grey only stands out by lightness, so when the accent or
  failed tone is a grey quieter than `dim` (`Roles::recedes`), focus takes
  body text and a destructive button draws as Neutral.
- Type, radius, space, elevation, motion and materials are token groups.
  Off-scale values are bugs; Rune and web raw-style-literal checks fail
  outside token owners and illustration paths.
- Accessibility modes (increased contrast, forced colours, reduced
  transparency and motion, dynamic type, right-to-left) are in the schema.

## Brand assets

Artwork (icons, logos, the fox) is not tokens. It comes from the private
`no-phux/phux-brand` library as versioned approved export bundles; the public
kit is at [phux.sh/brand](https://phux.sh/brand).

`brand.config.json` maps exports to local paths; `brand.lock.json` pins
version, archive SHA-256 and URL, and per-file checksums. Builds verify
committed bytes without private credentials.

```sh
just brand-check                          # verify committed assets against the pin
just brand-sync /path/to/bundle.zip SHA256  # install an approved bundle (or roll back)
just brand-restore                        # repair local drift from the public archive
```

- Change artwork in phux-brand and publish a version; never edit installed
  bytes or checksums here. Product code owns behavior, animation and packaging.
- The hourly `brand-update` workflow opens an ordinary PR on a new release.
  It never downgrades unless dispatched with explicit `version` and
  `allow_rollback=true`:

  ```sh
  gh workflow run brand-update.yml --repo no-phux/phux
  ```

- A rollback bundle must supply every required export; revert matching config
  and platform code with the pin. Never replace a published brand version.
- The wordmark is artwork, not a font; do not recreate it with a monospace
  face. `docs/assets/logo-light.svg` and `logo-dark.svg` back the README's
  `picture`; keep clearspace and alternative text.
- `packaging/AppIcon.png` is the app icon, not a wordmark.
  CLI, TUI, JSON and diagnostics output stay plain text: no splash or terminal
  art.
