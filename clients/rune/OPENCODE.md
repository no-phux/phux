# OpenCode timeline

A desktop build with the `opencode-view` feature can draw an OpenCode agent
session as OpenCode's own timeline, using `session-view` from
[opencode-rune](https://github.com/anomalyco/opencode-rune) (MIT) on the
window's palette. Release builds leave the feature off. With
`[labs] opencode-timeline = true`, an `AgentSession` whose provider is
`opencode` and that names its native session is listed beside its terminal,
and its pane shows the timeline read-only. With the lab off, or in a build
without the feature, nothing changes.

The rest of this page is how the feature is built, tried and kept in step
with Rune.

The `opencode-view` Cargo feature (off by default; desktop only) links
`session-view` and `opencode-kit` from opencode-rune at the commit
`Cargo.toml` pins. `Desk` implements session-view's `TimelineHost`
(`src/features/opencode/host.rs`), and the timeline paints with a `phux` theme
registered from the window's tokens, again whenever their version moves
(`theme.rs`). With `[labs] opencode-timeline` on, an `AgentSession` whose
provider is `opencode` and that has a native id is addressable. Its pane is
drawn without a terminal view, so nothing typed or pasted reaches a
terminal from it. With the lab off, or without the feature, every call in
`features/opencode` answers as before (`off.rs`).

```sh
cargo run --features opencode-view -- --socket /tmp/phux-test/s
just rune-snap /tmp/rune-frames opencode_timeline   # gallery/opencode-timeline-*.png
```

A transcript needs an OpenCode server. phux's server doesn't hand one out
yet, so `src/features/opencode/live.rs` is the seam. For local development only,
set both `PHUX_RUNE_DEV_OPENCODE_URL` (`http://127.0.0.1:4096`) and
`PHUX_RUNE_DEV_OPENCODE_PASSWORD`, then turn the lab on in Settings ›
Labs. The window then reads the shown session's messages and info and
follows the event stream, and never writes. Without the override, the pane
says it can't reach OpenCode and offers the session's terminal. The client
never reads OpenCode's `service.json`.

Not yet: the composer, permission and question docks, the phone, remote
forwards, and fetching media.

Bumping opencode-rune: set the new commit on both entries, run
`cargo update --manifest-path clients/rune/Cargo.toml -p session-view`,
and run the policy tests. `opencode_rune_pins_our_rune` fails, naming
both revisions, when that commit pins a different Rune than ours. A Rune
bump has the same constraint in reverse: move opencode-rune to a commit
on the same Rune, or bump Rune no further than opencode-rune's pin.
`scripts/package.sh` builds and writes notices for a feature build when
`PHUX_RUNE_FEATURES=opencode-view` is set.

The feature also unifies features into shared dependencies: rune's
`x11`, rune-kit's `markdown`, `math`, `mermaid` and `syntax`, and
serde_json's `preserve_order`. With that last one a JSON object keeps
its own key order, so code that shows or writes one in order picks the
order explicitly (question forms sort by field name). `just rune-check`
tests with `--all-features` and catches a case that depends on it.
