# phux architecture

phux keeps terminal processes alive independently of the UI. A daemon owns
sessions and resources. Clients attach over the wire, replicate terminal
output, and send input events back. A detached UI leaves its processes running.

## Crate map

The root Cargo workspace lives in `crates/`. These groups run from the lowest
dependency layer to the highest. Use the crate or symbol names to find the code.

| Layer | Where to look |
| --- | --- |
| Model and wire | `phux-core` owns domain records and the pure `apply` that changes their organization. `phux-protocol` owns frame encoding, wire types, messages, and capabilities. |
| Shared libraries | `phux-resource` defines kind-neutral stream and lifecycle interfaces. `phux-terminal-api` supplies the Terminal ports and `phux-agent-session` owns agent-session records. |
| Runtimes | `phux-server` hosts resources and connections. `phux-terminal` owns PTYs and the Terminal actor. `phux-client-core` applies wire frames and returns effects. `phux-client-runtime` drives native connections and replicas. `phux-client` exposes headless operations used by the CLI and MCP. |
| Adapters | `phux-tui` drives the terminal UI. `phux-client-ffi` exports Swift and Kotlin bindings. `phux-mcp` serves MCP over stdio. `phux-lua` runs scripts and plugin code. `phux-producer` publishes resources from external surfaces. `phux-agent-host` runs the guardian for native ACP sessions. |
| Composition | `phux` parses arguments, dispatches commands, and assembles the server, Terminal implementation, and clients. |

Other shared libraries are organized by responsibility.

- `phux-vt` wraps libghostty. `phux-record` handles asciicast and replay.
- `phux-config-core` finds and layers config. `phux-config` owns the schema and
  defaults. `phux-design` supplies theme tokens. `phux-plugin` defines plugin
  action contracts.
- `phux-dial` dials remote transports. `phux-beneath` supplies filesystem path
  primitives and `phux-git` wraps Git operations. `phux-work` owns the SQLite
  work store.
- `phux-agent-rules` defines agent detection manifests. `phux-usage` collects
  plan usage. `phux-perf` records timing and `phux-crash` restores the terminal
  on fatal signals.
- `phux-frozen` and `phux-wire-fixtures` supply persisted and wire test data.
  `phux-server-testkit` is runtime-layer scaffolding for tests that start a
  server and terminal kind.

The desktop and mobile app in `clients/rune` (code name Rune) and the browser
client in `clients/phux-web` have their own Cargo workspaces. The app uses the
native client runtime. The browser and TUI
drive the client kernel in their own loops. Host packages in `integrations/`
call the CLI. The Neovim companion in `plugins/nvim` has a separate workspace.

## Invariants

- **The model and wire are independent.** The server translates generational
  core keys to wire IDs in `id_bridge`. A wire ID is unique for the lifetime of
  its server incarnation.
- **The host talks to kinds through ports.** `ResourceOps` and the Terminal
  ports let the server host a Terminal with the PTY and libghostty owned by
  `phux-terminal`. The executable supplies the implementation. The server
  production graph is free of the Terminal implementation, VT engine, and
  client state.
- **Terminal output is bytes and input is events.** A client bootstraps a
  replica, then applies the ordered VT stream. The server encodes structured
  key, mouse, focus, and paste events using the current terminal modes. The
  TUI paints pane content from its replica and uses ratatui for chrome.
- **Live terminals stay on their owning thread.** The server uses a
  current-thread Tokio runtime and `LocalSet` for the `!Send` libghostty
  terminal. Release the `ServerState` lock before awaiting. Other threads
  receive snapshots and messages.
- **Stream work belongs to one reservation.** Attach reserves a generation
  before awaiting. Publication, cancellation, and cleanup can affect only
  that generation. Natural close drains the admitted emitter before sending
  `RESOURCE_CLOSED`.
- **The client kernel owns state transitions.** I/O loops provide frames and
  monotonic time observations, then execute the returned effects. The native
  runtime only folds completed work into the connection epoch that issued it.

## Checking a dependency

Run `just crate-layers-check` when changing a root workspace dependency. Cargo
metadata supplies actual package names and declarations, including renamed,
inherited, optional, build, and target-specific dependencies. The check runs
offline without resolving external packages or compiling Rust.

Normal and build dependencies among phux crates can point within their layer
or down. The model and wire each have zero such dependencies. Their sole
internal test edge is `phux-core` to `phux-frozen`. The other layers may use
higher crates in dev dependencies for integration tests. New workspace crates
need a layer in `tools/src/cargo/crate-layers.ts`.

`bun tools/main.ts build-features-check` checks narrower constraints on the
resolved production graph, including the server's engine independence and
the headless MCP build.

See the [detailed architecture](docs/architecture.md) for process ownership,
upgrade and stream lifecycle, and the [protocol](docs/protocol.md) for wire
compatibility rules.
