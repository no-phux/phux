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

## Reaching OpenCode

A transcript comes from the OpenCode server behind the session, which the
phux server names (`src/features/opencode/live.rs`). When a timeline pane
is on screen and the server advertises `AGENT_SESSION_ENDPOINT`, the
window asks it once for that session
([Agent provider endpoints](../../docs/protocol-files.md#agent-provider-endpoints)).
The answer is a loopback URL on the server's machine and its HTTP Basic
password. A window on this machine connects to the URL. A window on
another machine forwards the port through its own phux connection, as a
`localhost` link does, and connects to the local end. That forward is
listed in the palette and stops with the connection. Panes whose answers
name the same server share one connection. The window reads messages,
session info and the event stream, and never writes. It never reads
OpenCode's `service.json` itself. A prompt sent from elsewhere (phux's ACP
host, another client) reaches the stream only as an inbox delivery, so the
window reads that session's messages again when one is delivered.

The password stays in memory in phux's redacting `EndpointSecret`, never
in logs, diagnostics, snapshots or settings. A pane that leaves the screen
drops its state, a connection no shown pane uses drops, and a new phux
connection or machine drops every connection, credential and transcript.
opencode-kit keeps the Basic header in its workers until they notice the
connection dropped, and doesn't zero it.

When there is no endpoint, the pane says why in one or two plain
sentences (`why.rs`) and offers **Open the terminal**. If a transcript is
already held, the timeline stays and the reason replaces the stream state
above it. A service that isn't running yet (`missing`, `stale`), a pane
with no program (`no_process`), a file being fixed (`malformed`,
`untrusted`, `not_loopback`), a lost connection, a forward that failed, a
password OpenCode turned away, and a session the service doesn't have are
asked again after 2, 4, 8 ... up to 60 seconds. The window wakes only for
the next ask, and only for panes on screen. The rest (`no_endpoint`,
`forward_disabled`, `not_shared_service`, permission denied, an older
server, an answer it can't read, a satellite's session, an unknown sign-in
scheme) wait until the pane is shown again or the connection changes. An
event stream that stays down asks the server again, in case the service
moved or stopped.

To try it, run a dev server on a temp socket and an OpenCode background
service as the same user (`opencode service start`), launch
`phux launch opencode --acp --session work`, and open the agent session
with the lab on.

Not yet: the composer, permission and question docks, the phone, and
fetching media.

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
