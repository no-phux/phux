# Contributing

Before adding a feature, [open an issue](https://github.com/no-phux/phux/issues).
Describe the task and where the existing commands fall short.

```sh
mise install        # or: nix develop
just hooks-install  # once per clone
just doctor
just check
```

See [Development](./docs/development.md) for per-area setup and gates,
[Architecture](./docs/architecture.md) for crate boundaries, and
[crate layers](./ARCHITECTURE.md) for the crate map and dependency rules.

```text
branch → focused test → just check → pull request → squash merge
```

## Before review

- Test what you change: wire changes get `proptest` roundtrips and `insta`
  snapshots; state machines get transition tests; bug fixes get a regression
  test that fails on the bug.
- Wire changes use a feature bit or skippable field, not a version bump
  ([protocol](./docs/protocol.md#changing-the-wire)).
- No new dependency without a paragraph in the PR explaining why.
- Every `unsafe` block carries a `// SAFETY:` comment naming the invariant.
- Give each fact one home. Link to generated reference pages for flags and
  defaults. Use `just docs-gen` to regenerate them and `just docs-check`
  to check links and commands. Keep links out of a guide's first paragraph:
  the website turns it into a plain-text summary.
- Update [the docs index](./docs/README.md) and Beads (`bd`) for public changes.
  Record lasting design constraints in [decisions](./docs/decisions.md).
- PRs are squash-merged; the PR title drives Release Please. Draft PRs skip
  compile lanes, and required `ci` runs once ready.

## Not accepted

- A feature in core or the server that a plugin can be, or that a plugin could be
  with one more hook ([core or plugin](./docs/decisions.md#core-or-plugin)).
- Another scripting language. Use [Lua](./docs/lua.md) or call `phux` from a script.
- Loading third-party native plugins into the server. Use [plugin commands](./docs/plugins.md).
- A homegrown selection, extraction, or image-placement engine (belongs to
  libghostty; phux owns search policy over loaded history).
- Homegrown crypto (use TLS, SSH, and Unix permissions).
- tmux behavior "for compatibility" where phux has a reason to differ.
