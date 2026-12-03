# Contributing

phux is picky about what it takes on. The multiplexers before it each grew
a scripting language, a plugin host, a config DSL, and a copy mode, and that
accreted surface is now the thing nobody can finish refactoring. Every
feature declined is one that never has to keep working across every future
version of the wire. If a change adds surface, expect to argue for it; an
[issue](https://github.com/no-phux/phux/issues) before a PR saves
everyone time.

## Setup

```sh
mise install        # or: nix develop
just doctor
just check
```

[Development](./docs/development.md) has the per-area setup, the gates, and
what CI runs. [Architecture](./docs/architecture.md) says where things are
and why. A GitHub issue or PR is enough to coordinate.

## Bar for a change

- The applicable CI lanes pass. Iterate with the scoped gates; run
  `just check` before pushing; it runs the lanes CI selects from the diff.
- Test what you change. Wire changes get `proptest` roundtrips and `insta`
  snapshots; state machines get transition tests; bug fixes get a
  regression test that fails on the bug.
- A CLI, config, or widget change regenerates `docs/reference/` with
  `just docs-gen`. A wire change regenerates `docs/spec/wire-schema.json`
  and is gated on a feature bit, not a version bump
  ([protocol](./docs/protocol.md#changing-the-wire)).
- No new dependency without a paragraph in the PR saying why.
- Library crates forbid `unsafe` by default. Where it is allowed, clippy
  (`undocumented_unsafe_blocks`) demands a `// SAFETY:` comment; make it name
  the invariant.
- Public items in library crates have doc comments.

## Docs

Hand-written pages live in `docs/*.md` and are short on purpose. Anything
the binary can state (commands, flags, settings, environment variables,
exit codes, hook events, wire frames) is generated into `docs/reference/`
and `docs/spec/`; link to it rather than restating it, so there is one
place to be wrong. Leave out version numbers, dates, and counts that will
rot. Plain sentences; sentence-case headings; no frontmatter.

`just docs-check` gates them.

Public behavior changes update their live task/interface home together
with relevant tests, examples and generated references. Keep generated
CLI/config/schema facts generated; keep each source-ownership map and
its rationale in one home, linked from task entry points. A new guide must
be discoverable from `docs/README.md` and its task parent; update the
website consumer's navigation/routes when pages or anchors change.

A future decision records a short reason and PR in its live home; a
constraint that closes off a design space is also linked from
[architecture: decisions](./docs/architecture.md#decisions). A bug fix is
not a new decision. Query [history](./docs/architecture.md#historical-decisions)
deliberately; still-current invariants stay live, not only in Git. No
parallel narrative for every function or TODO ledger is needed.

## Not accepted

- An embedded scripting language. Commands are typed messages; write a
  script and call `phux`.
- An in-process plugin host. Plugins are external processes declared in
  config.
- A homegrown selection, extraction, or image-placement engine. Those belong
  to libghostty; phux owns the search policy over its leased, loaded history.
- Homegrown crypto. TLS, SSH, and Unix permissions.
- tmux behavior "for compatibility" where phux has a reason to differ.

## Git

Run `just hooks-install` once per clone.

- PRs are squash-merged. The squashed subject is what Release Please reads:
  `feat:` bumps the minor, `fix:` the patch, and a non-conventional subject
  is left out of the changelog.
- Draft PRs skip the compile lanes and report a passing `ci (draft)`; the required `ci` stays pending until ready. `commitlint` still runs.

## Before you open the PR

- Did the public API change? Are the doc comments right?
- Did wire bytes change? Could it have been a capability instead of a
  version bump?
- Did a doc gain a sentence about behavior that does not exist yet?
- Is there a simpler shape with fewer abstractions?
- Could someone read this cold and understand it?
