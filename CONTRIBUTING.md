# Contributing

phux is picky about what it takes on. Every feature declined is one that never
has to keep working across every future version of the wire. If a change adds
surface, open an [issue](https://github.com/no-phux/phux/issues) first.

```sh
mise install        # or: nix develop
just hooks-install  # once per clone
just doctor
just check
```

See [Development](./docs/development.md) for per-area setup and gates,
[Architecture](./docs/architecture.md) for crate boundaries, and
[crate layers](./ARCHITECTURE.md) for the crate map and its dependency rules.

## Judgment bar

Automated gates enforce formatting, lints, `unsafe`/`missing_docs` lists
(`tools/src/policy/crate-attributes.test.ts`), conventional commit headers,
generated docs (`just docs-gen`, `just docs-check`), and frozen fixtures.
Review checks what gates cannot:

- Test what you change: wire changes get `proptest` roundtrips and `insta`
  snapshots; state machines get transition tests; bug fixes get a regression
  test that fails on the bug.
- Wire changes use a feature bit or skippable field, not a version bump
  ([protocol](./docs/protocol.md#changing-the-wire)).
- No new dependency without a paragraph in the PR saying why.
- Every `unsafe` block carries a `// SAFETY:` comment naming the invariant.
- Keep hand-written docs short and free of version numbers, dates, and counts
  that rot; update the live task home and `docs/README.md` with public changes.
  Record a constraint that closes off a design space in
  [decisions](./docs/decisions.md).
- PRs are squash-merged (the PR title drives Release Please). Draft PRs skip
  compile lanes; required `ci` runs once ready.

## Not accepted

- An embedded scripting language (write a script and call `phux`).
- An in-process plugin host (plugins are external processes).
- A homegrown selection, extraction, or image-placement engine (belongs to
  libghostty; phux owns search policy over loaded history).
- Homegrown crypto (use TLS, SSH, and Unix permissions).
- tmux behavior "for compatibility" where phux has a reason to differ.
