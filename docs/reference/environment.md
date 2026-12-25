# Environment variables

Environment variables phux reads. `phux help environment` prints the same table.

<!--
GENERATED FILE - do not edit. A unit test byte-compares this page
against `phux gen-reference-docs` output and fails on any drift, so
hand edits do not survive. Regenerate with `just docs-gen`.
-->

Every environment variable the `phux` binary reads, from the canonical in-code table that also renders `phux help environment`. A flag always wins over its variable (`--socket` over `PHUX_SOCKET`, `phux server --quic` over `PHUX_QUIC_ADDR`).

| Variable | Meaning |
|---|---|
| `PHUX_SOCKET` | Server socket. `--socket` wins. The `default` profile uses $XDG_RUNTIME_DIR/phux/phux.sock; when XDG_RUNTIME_DIR is unset, /run/user/<uid>/phux/phux.sock if that directory exists, else /tmp/phux-$USER/phux.sock. |
| `PHUX_PROFILE` | Selects the default socket and state directories, keeping sessions and logs separate. If blank or unset, debug builds and binaries under Cargo's target/ use `dev`; others use `default`. Run `phux doctor` to see the active profile. |
| `PHUX_UI` | `rust` or `blood`: the terminal UI of this attach, over `labs.blood-ui`. Only phux from the blood channel has the Blood UI, and uses it by default. |
| `PHUX_TIMEOUT` | Seconds to wait for the server to answer the handshake and each request (default 10; `0` waits forever). On expiry the verb exits 4; a value that is not a number exits 2. Streams (attach, watch, forward) are bounded only until their handshake. |
| `PHUX_CHAT_RECORD` | Private record selected by `phux chat run` (absolute path). Scopes mail only, never path claims or terminal authority. A bad record fails closed; no fallback to another store. |
| `PHUX_WS_ADDR` | Also accept WebSocket clients on HOST:PORT. Equivalent to `phux server --listen`, which overrides it. |
| `PHUX_WS_SECURE` | Force TLS and token auth on a loopback --listen address, to exercise the remote path locally. |
| `PHUX_WS_ALLOWED_ORIGINS` | Browser origins a plaintext loopback --listen address admits beyond loopback pages: comma-separated exact origins, or `*` behind a proxy that checks origins itself. A machine policy's websocket-origins replaces it. |
| `PHUX_WS_TLS_CERT` | Operator-supplied server certificate (PEM), instead of the |
| `PHUX_WS_TLS_KEY` | auto-provisioned self-signed pair used off-loopback. |
| `PHUX_WS_TOKENS` | Pairing-token store the server reads and `phux pair` writes. |
| `PHUX_QUIC_ADDR` | Also accept QUIC clients on HOST:PORT. Equivalent to `phux server --quic`, which overrides it. |
| `PHUX_NO_AUTO_LISTEN` | Set (to anything) to keep the server from auto-binding a remote listener on the private network address. |
| `PHUX_WORKLOAD_CA` | The server's workload CA certificate. Default: workload-ca.pem in the state directory. With this, PHUX_WORKLOAD_CA_KEY, or PHUX_WORKLOAD_KEYS set, `[policy] mode` must be set too. |
| `PHUX_WORKLOAD_CA_KEY` | Its private key. Default: workload-ca.key in the state directory. |
| `PHUX_WORKLOAD_KEYS` | Registry of the client keys the server admits. Default: workload-keys in the state directory. enrollment-tickets and workload-org-roots/ move with it. |
| `PHUX_WORKLOAD_CERT` | Client certificate (PEM) a remote dial presents when the host entry names none. Set with PHUX_WORKLOAD_KEY; one alone is an error. |
| `PHUX_WORKLOAD_KEY` | Private key of PHUX_WORKLOAD_CERT. |
| `PHUX_WORKLOAD_REQUIRE_PAIRED` | Set (to anything) to refuse a server that does not request the PHUX_WORKLOAD_CERT identity. |
| `PHUX_AGENT_DETECT` | Set to `0` to turn agent detection off. Panes still publish their foreground process (`phux.pane-occupant/v1`) and the TCP ports they listen on. |
| `PHUX_AGENT_RULES_DIR` | Directory of *.toml agent manifests that override or extend the built-in ones; empty means none. Default: $XDG_CONFIG_HOME/phux/agent-rules, else ~/.config/phux/agent-rules. |
| `PHUX_UPLOAD_DIR` | Where the server lands file uploads (PUT_FILE). Default: $XDG_DATA_HOME/phux/uploads, else ~/.local/share/phux/uploads. |
| `PHUX_UPLOAD_MAX_BYTES` | Total bytes of finished and partial uploads the server keeps before refusing more (default 8 GiB; 0 = no limit). |
| `PHUX_UPLOAD_MAX_FILES` | Uploads, finished or partial, the server keeps before refusing a new one (default 10000; 0 = no limit). |
| `PHUX_SSH` | OpenSSH-compatible program used to reach ssh:// hosts and linked machines (default: `ssh` on PATH). |
| `PHUX_OVERLAY_ADDRS` | Comma-separated concrete unicast IPs for any private network (e.g. Defguard/WireGuard). Overrides overlay discovery for pair, doctor, and auto-listen. Empty or invalid disables discovery without fallback. First IP is the auto-bind IP. Explicit --listen/--quic still win. Set in the service env and pairing shell; this does not install or configure a VPN. Set, it also keeps `phux pair` links off MagicDNS names. |
| `PHUX_TAILSCALE` | Tailscale-compatible CLI used to detect the overlay address (default: `tailscale` on PATH) for `phux pair`, `phux doctor`, and the server's auto-bound remote listener. When set and PHUX_OVERLAY_ADDRS is unset, it is the only source: a command reporting nothing disables overlay discovery. `phux pair` also reads its `status --json` for the host's MagicDNS name, which its links name instead of the address. |
| `PHUX_AUTO_SPAWN_EXIT_AFTER_IDLE` | Idle limit in seconds (1..=86400) for an auto-spawned server, as if started with `phux server --exit-after-idle`. Unset means no limit. For test harnesses and CI jobs that cannot guarantee their own cleanup runs. |
| `PHUX_ALLOW_NESTED` | Set (non-empty) to let `phux`, `phux attach`, and `phux new` attach from inside one of the same server's panes, which they otherwise refuse (exit 2). |
| `PHUX_NO_UPDATE_CHECK` | Set (non-empty) to keep the terminal UI from looking for a newer phux when it attaches, as `[update] check = false` does. |
| `PHUX_LOG` | Write logs to this file (the server tees to it; the client writes only here). |
| `PHUX_DEV` | Set to `1`, `true`, `yes`, or `on` to enable dev telemetry: server heap accounting. Off by default. |
| `PHUX_LOG_FORMAT` | `text` (default) or `json`: the log line format. |
| `RUST_LOG` | tracing level filter, e.g. `phux=debug`. |
| `NO_COLOR` | Set (non-empty) to keep human output plain, including help and diagnostics. Overrides CLICOLOR_FORCE; `--color=always` overrides it. |
| `CLICOLOR_FORCE` | Set (non-empty, not `0`) to colour human output even when piped. NO_COLOR and TERM=dumb still win. |
| `CLICOLOR` | Set to `0` to disable colour in human output unless forced. Otherwise colour follows each destination stream's terminal. `--color=always\|never` overrides every colour variable. |
| `TERM` | Set to `dumb` to keep human output plain, even when forced. |

Run `phux server --listen 127.0.0.1:8787` to expose a port, with `[policy] mode = "paired"` in config.toml; see `phux server --help` for the remote and TLS details.

## The `PHUX_` prefix

phux owns every name that starts with `PHUX_`. A plugin, a distro or a script of your own names its variables another way. The table above is what you set; the names below are set by phux for the programs it runs, or belong to its installer and its repository. A `PHUX_*` variable that is on neither list is a typo or comes from another version: `phux` says so on a terminal, and `phux doctor` lists it.

### Set in a pane

The server sets these for the program a pane runs. `PHUX_TERMINAL_ID` is the pane's id as bare digits; `phux` verbs read it to mean "this pane" in a process that still runs there.

`PHUX_FD_SHRINK_CWD`, `PHUX_FD_SHRINK_STRICT_CWD`, `PHUX_TERMINAL_ID`, `PHUX_ZDOTDIR`

### Set for an agent

phux sets these when it starts or wraps an agent, and the agent integrations read them. A launch template spells two of them as `${PHUX_AGENT_SESSION_ID}` and `${PHUX_RESUME_TOKEN}`.

`PHUX_AGENT_ADDRESS`, `PHUX_AGENT_EMIT_RAW`, `PHUX_AGENT_ID`, `PHUX_AGENT_KIND`, `PHUX_AGENT_NAME`, `PHUX_AGENT_PHUX_BIN`, `PHUX_AGENT_REPORTING`, `PHUX_AGENT_TRANSCRIPT`, `PHUX_BIN`, `PHUX_RESUME_TOKEN`

### Set for hooks, plugin actions and link handlers

phux sets these for a command it runs on an event, a plugin action or an opened link. [Plugins](../plugins.md) says which command gets which.

`PHUX_ACTION_CONTEXT`, `PHUX_BRANCH`, `PHUX_CLIENT_ID`, `PHUX_EVENT`, `PHUX_EXIT_CODE`, `PHUX_FOCUS`, `PHUX_FROM`, `PHUX_LINK_CWD`, `PHUX_LINK_HOST`, `PHUX_LINK_LINE`, `PHUX_LINK_PANE`, `PHUX_LINK_PATH`, `PHUX_LINK_URL`, `PHUX_PANE`, `PHUX_PLUGIN_ACTION_ID`, `PHUX_PLUGIN_EVENT_ID`, `PHUX_PLUGIN_ID`, `PHUX_PLUGIN_INVOCATION`, `PHUX_PLUGIN_NAME`, `PHUX_PLUGIN_PANE_ID`, `PHUX_PLUGIN_ROOT`, `PHUX_PLUGIN_STATE`, `PHUX_PLUGIN_STATE_ROOT`, `PHUX_PLUGIN_VERSION`, `PHUX_REPO`, `PHUX_SESSION`, `PHUX_TO`, `PHUX_WINDOW`, `PHUX_WORKTREE`

### Read by the agent integrations

Settings of the packages under `integrations/`, which run the `phux` CLI.

`PHUX_AGENT_TIMEOUT`, `PHUX_CONTEXT_AWARENESS`, `PHUX_TARGET`

### Read by the MCP server

The launcher sets this for a share-only MCP process. A nonblank UTF-8 value limits its tools to share tools and operation status; an empty, blank or non-UTF-8 value refuses startup. It does not authenticate the caller or scope share access: calls still use the owner Unix socket.

`PHUX_SHARE_KEY`

### Passed between phux processes

One phux process sets these for another: an upgrade handoff, a service manager's unit, an ssh bridge. Setting one by hand is not supported.

`PHUX_ALT_SCREEN_HANDOFF`, `PHUX_ASKPASS`, `PHUX_MCP_SUCCESSOR`, `PHUX_MISSION_CHILD`, `PHUX_MISSION_EXPECT_BUSY`, `PHUX_MISSION_OP`, `PHUX_MISSION_PATH`, `PHUX_MISSION_TITLE`, `PHUX_PROBE_BUILD_KIND`, `PHUX_PROBE_UPGRADE_BLOB`, `PHUX_RECOVERY_TEST_SOCKET`, `PHUX_SERVICE_MANAGED`, `PHUX_UPGRADE_LOG_LEVEL`, `PHUX_UPGRADE_PRIVACY_AT_START`, `PHUX_UPGRADE_SNAPSHOT_DIR`, `PHUX_UPGRADE_SOURCE_EXE`, `PHUX_VISITS`

### Unstable

Read by the binary for tuning, diagnosis and maintainers' own verbs. They can change or go without notice. `PHUX_BLOOD_TUI` does nothing unless phux was built with its `blood-tui` feature. `PHUX_WORKLOAD_MTLS` is retired and refused with the setting that replaced it; `PHUX_WT_ADDR` is retired with the WebTransport listener and ignored with a warning.

`PHUX_AGENT_IDENTIFY_RECHECK_MS`, `PHUX_AGENT_STARTUP_GRACE_MS`, `PHUX_BLOOD_TUI`, `PHUX_BRIDGE_WRITE_TIMEOUT_MS`, `PHUX_DEMO_PANE`, `PHUX_DIRECT_PROBE_TIMEOUT_MS`, `PHUX_DISTROS_DIR`, `PHUX_ECHO_FAST`, `PHUX_ECHO_HOPS`, `PHUX_ENSURE_TIMEOUT_SECS`, `PHUX_FRAME_INTERVAL_MS`, `PHUX_INPUT_GRACE_MS`, `PHUX_MISSION_PROJECTOR_DELAY_MS`, `PHUX_MISSION_SUBSCRIBE_AFTER`, `PHUX_NO_PANE_SCOPE`, `PHUX_PLUGIN_GIT_TIMEOUT_MS`, `PHUX_REC_MARK_DIR`, `PHUX_RENDER_PROF`, `PHUX_REQUIRE_PAIRED`, `PHUX_TTY_READINESS`, `PHUX_WORKLOAD_MTLS`, `PHUX_WORK_IDLE_EXIT_SECS`, `PHUX_WSL_DISTRO`, `PHUX_WT_ADDR`

### Read by the installer

The install script reads these; [Install](../install.md) documents the ones meant to be set.

`PHUX_CHANNEL`, `PHUX_DESKTOP_APPLICATIONS_DIR`, `PHUX_DESKTOP_EXEC`, `PHUX_DESKTOP_ICON`, `PHUX_INSTALL_DIR`, `PHUX_NO_MODIFY_PATH`, `PHUX_NO_REPO`, `PHUX_NO_SERVICE`, `PHUX_OS_RELEASE`, `PHUX_REPO_URL`, `PHUX_REQUIRE_SIGNATURE`, `PHUX_VERSION`

### Repository tooling

The build, the test runners, the release workflows and the development scripts of the phux repository. Normal product builds do not use these as runtime settings; optional qualification builds may read explicit test switches.

`PHUX_AUTO_RELEASE`, `PHUX_BASE_SHA`, `PHUX_BINARY`, `PHUX_BLESS_FROZEN`, `PHUX_BLESS_WEB_FIXTURE`, `PHUX_BLOOD_CLIENT`, `PHUX_BLOOD_CLIENT_ID`, `PHUX_BUILD_ANCESTORS`, `PHUX_BUILD_BLOOD`, `PHUX_BUILD_CHANNEL`, `PHUX_BUILD_SHA`, `PHUX_CI_MBX`, `PHUX_DECODE_FUZZ_ITERS`, `PHUX_DECODE_FUZZ_SEED`, `PHUX_DEMO_REPO`, `PHUX_DESKTOP_DEV_SOCKET`, `PHUX_DEV_CODESIGN_IDENTITY`, `PHUX_E2E`, `PHUX_ENV`, `PHUX_FFI_IOS_DEPLOYMENT_TARGET`, `PHUX_FFI_MACOS_DEPLOYMENT_TARGET`, `PHUX_GALLERY_OWNER`, `PHUX_GLIBC_MAX`, `PHUX_LIVE_PATH_TABLE_ONLY`, `PHUX_MACOS_MIN_MAX`, `PHUX_MBX_EXPORT_HEADROOM`, `PHUX_MINISIGN_SECRET_KEY`, `PHUX_NEXTEST_FILTERSET`, `PHUX_NEXTEST_PARTITION`, `PHUX_NO_FORGE`, `PHUX_NO_MBX`, `PHUX_NVIM_BIN`, `PHUX_PACKAGES_GPG_KEY`, `PHUX_PACKAGES_PUBLIC_KEY`, `PHUX_PACKAGES_URL`, `PHUX_PERF_BASELINE_UPDATE`, `PHUX_PHONE_CONFIG`, `PHUX_PHONE_HOME`, `PHUX_PHONE_REPO`, `PHUX_PIXELS_DUMP`, `PHUX_PI_REAL_SMOKE`, `PHUX_PRIMARY_CHECKOUT`, `PHUX_PRUNE_BASE`, `PHUX_RELEASE_ARTIFACT`, `PHUX_REV`, `PHUX_RUNE_FEATURES`, `PHUX_RUNE_QUALIFICATION`, `PHUX_RUNE_QUALIFY`, `PHUX_SCRUB_CANARY`, `PHUX_SOAK_ROUNDS`, `PHUX_TOOLCHAIN_DIR`, `PHUX_TRACE_DIR`, `PHUX_UNIT_MODE`, `PHUX_UNIT_TARGETS`, `PHUX_UPDATE_MIGRATE_GOLDENS`, `PHUX_UPDATE_MISSION_GOLDENS`, `PHUX_UPDATE_WIRE_SCHEMA`, `PHUX_VERSION_LABEL`, `PHUX_WORKTREE_LEASE_SECONDS`, `PHUX_WORKTREE_OWNER`, `PHUX_WORKTREE_TAKEOVER`, `PHUX_WORK_TEST_OWNED`

### Open names

- `PHUX_*_SESSION_ID`: the native session id an agent integration's `[session_identity] native_env` names.
- `PHUX_NATIVE_*`: reserved for the native agent host; a launch that sets one is refused.
- `PHUX_TEST_*`: test hooks; debug builds and the repository's own tests read them.
