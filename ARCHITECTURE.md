# phux architecture

phux keeps terminal processes alive independently of the UI. A daemon owns
sessions and resources. Clients attach over the wire, replicate terminal
output, and send input events back. A detached UI leaves its processes running.

## Crate map

Root crates live in `crates/`. Layers run from lowest to highest and match
`tools/src/cargo/crate-layers.ts`; a crate depends only on lower or same
layers, with higher crates allowed as dev dependencies for integration tests.

| Layer | Crates |
| --- | --- |
| Model and wire | `phux-core`, `phux-protocol` |
| Shared libraries | `phux-agent-rules`, `phux-agent-session`, `phux-beneath`, `phux-chat`, `phux-config`, `phux-config-core`, `phux-creator-kit`, `phux-design`, `phux-dial`, `phux-frozen`, `phux-git`, `phux-perf`, `phux-plugin`, `phux-record`, `phux-resource`, `phux-screen`, `phux-share`, `phux-talk`, `phux-terminal-api`, `phux-tile`, `phux-usage`, `phux-vt`, `phux-wire-fixtures`, `phux-work` |
| Runtimes | `phux-client`, `phux-client-core`, `phux-client-runtime`, `phux-edge`, `phux-old-server`, `phux-server`, `phux-terminal` |
| Adapters | `phux-document`, `phux-lua`, `phux-mcp`, `phux-page`, `phux-window` |
| Composition | `phux` |

- `phux-core` owns domain records and pure state transitions (`apply()`).
  `phux-protocol` owns frame encoding, wire types, messages, capabilities,
  and the kind catalog. The two do not depend on each other.
- `phux-resource` defines kind-neutral stream and lifecycle interfaces.
  `phux-terminal-api` owns Terminal ports; `phux-agent-session` owns agent
  session records. `phux-terminal` owns PTYs and the libghostty actor.
- `phux-client-core` keeps a client's sessions and pictures without I/O;
  `phux-client-runtime` dials, signs in, pairs and forwards ports;
  `phux-client` exposes headless operations behind the CLI and MCP.
- `phux-vt` wraps libghostty; `phux-record` handles asciicast and replay.
  `phux-config-core` finds and layers config; `phux-config` owns schema and
  defaults; `phux-design` supplies theme tokens; `phux-plugin` defines plugin
  action contracts.
- `phux-dial` dials remote transports; `phux-beneath` owns filesystem path
  primitives; `phux-git` wraps Git; `phux-work` is the SQLite store
  of mail and claims.
- `phux-talk` speaks with agents through their own APIs, for the server alone;
  the app gets a conversation in words that name no agent.
- `phux-agent-rules` defines detection manifests; `phux-usage` collects plan
  usage; `phux-perf` records timing; `phux-frozen` and `phux-wire-fixtures` supply test data;
  `phux-creator-kit` checks any creator against the contract in
  `phux-resource`; `phux-old-server` is runtime test scaffolding.

The desktop/mobile app in `clients/rune` (code name Rune) and the Neovim
companion in `plugins/nvim` have their own Cargo workspaces. The app uses the
native client runtime. Host packages in
`integrations/` call the CLI.

## Invariants

- **Model and wire are independent.** The server bridges generational core
  keys to wire IDs in `id_bridge`. A wire ID is unique for its server
  incarnation.
- **The host talks to kinds through ports.** `ResourceOps` and the Terminal
  ports let the server host a Terminal while PTY and libghostty stay in
  `phux-terminal`. The executable injects the implementation; the server's
  production graph contains no Terminal implementation, VT engine, or client
  state.
- **Terminal output is bytes; input is events.** A client bootstraps a
  replica, then applies the ordered VT stream. The server encodes structured
  key, mouse, focus, and paste events for the current terminal modes. The
  terminal UI paints both panes and chrome from cells of its own.
- **Live terminals stay on their owning thread.** A current-thread Tokio
  runtime and `LocalSet` host the `!Send` libghostty terminal. Release the
  `ServerState` lock before awaiting. Other threads receive snapshots and
  messages.
- **Stream work belongs to one reservation.** Attach reserves a generation
  before awaiting. Publication, cancellation, and cleanup affect only that
  generation. Natural close drains the admitted emitter before
  `RESOURCE_CLOSED`.
- **The client kernel owns transitions.** I/O loops provide frames and
  monotonic time observations, then execute returned effects. The native
  runtime folds completed work only into the connection epoch that issued it.

## Checking a dependency

Run `just crate-layers-check` after changing a root workspace dependency.
Cargo metadata supplies actual package names and declarations, including
renamed, inherited, optional, build, and target-specific dependencies. The
check runs offline without resolving external packages or compiling Rust.

The model and wire layers have zero internal dependencies; their sole test
edge is `phux-core` to `phux-frozen`. New workspace crates need a layer in
`tools/src/cargo/crate-layers.ts`.

`bun tools/main.ts build-features-check` checks narrower production-graph
constraints, including the server's engine independence and the headless MCP
build.

See the [detailed architecture](docs/architecture.md) for process ownership,
upgrade and stream lifecycle, and the [protocol](docs/protocol.md) for wire
compatibility rules.
