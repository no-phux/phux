# File locations

Where phux keeps its socket, config, state, logs, and credentials.

<!--
GENERATED FILE - do not edit. A unit test byte-compares this page
against `phux gen-reference-docs` output and fails on any drift, so
hand edits do not survive. Regenerate with `just docs-gen`.
-->

phux splits its files across the XDG base directories: config (hand-written, follows you between machines), data (installed packages), runtime (expected to disappear on reboot), and state (survives across runs but is not config). Paths below are symbolic; each rule names its fallback when the environment variable is unset.

## Profiles

Every runtime and state path carries the active **profile**, so a development build cannot touch the installed build's socket, sessions, or logs. The profile is `$PHUX_PROFILE` when set; otherwise `dev` for a binary that is not an installed release (a debug build, or one under a Cargo `target/` directory); otherwise `default`.

The `default` profile is unsuffixed — `phux` — so paths created by earlier releases stay valid. Any other profile suffixes the directory name: `phux-dev`, `phux-<name>`. Below, `<profile-dir>` means `phux` or `phux-<profile>` accordingly. `phux doctor` reports the resolved profile.

## Socket

The Unix domain socket every consumer dials and the server binds:

1. `$PHUX_SOCKET` if set (an explicit `--socket` flag still overrides it);
2. `$XDG_RUNTIME_DIR/<profile-dir>/phux2.sock` if `XDG_RUNTIME_DIR` is set;
3. `/run/user/<uid>/<profile-dir>/phux2.sock` if `XDG_RUNTIME_DIR` is unset and that login runtime directory exists and is owned by this user (sessions such as Tailscale SSH or cron that omit the variable still reach the systemd `--user` server);
4. `/tmp/phux-<user>[-<profile>]/phux2.sock` otherwise.

The parent directory is created mode `0700`. Its sibling `phux2.sock.spawn.lock` serialises auto-spawn so concurrent invocations elect one server rather than racing to bind.

A socket file whose server has died is *stale*, not a server: liveness is established by connecting, never by the file existing. A stale entry is removed and a server started, so an uncleanly killed server cannot wedge later invocations.

## Config

`$XDG_CONFIG_HOME/phux/config.toml`, falling back to `~/.config/phux/config.toml` when `XDG_CONFIG_HOME` is unset. A missing config file is not an error (the embedded defaults apply); there is no global config-path flag — set `XDG_CONFIG_HOME` to isolate configuration for a test or an alternate environment. `phux config path` prints the resolved path.

The `known-authorities` file holds the certificate authority each paired server's leaf was issued by, one line per server keyed by the `[[remote]]` entry's `cert-fingerprint`. Pairing writes it (`phux host add`, `--code`); a connection never does. A server presenting another CA is refused. Delete a line to forget a pin.

## State

The state directory is `$XDG_STATE_HOME/<profile-dir>`, falling back to `~/.local/state/<profile-dir>` when `XDG_STATE_HOME` is unset or empty:

```
$XDG_STATE_HOME/<profile-dir>/
├── machine-id          # the machine this directory belongs to
├── machines/<id>/      # another machine's state, when this home is shared
├── server.log          # the ONE server log, both spawn paths
├── server.log.1..4     # older generations, rotated while live
├── server-starts.log   # one line per server start (crash-loop check)
├── audit/              # signed audit log, its rotations, and its key (0700)
├── client-<pid>.log    # opt-in interactive-client log
├── client-crash.log    # last words of a Blood client that crashed
├── onboarding.json     # versioned first-use journey progress
├── onboarding.lock     # serializes first-use moment delivery
├── plugin-runs.jsonl   # recent plugin action/hook/startup runs (phux plugin log)
├── plugin-startup/     # [[startup]] sidecar logs, pidfiles, and state
├── remote-cert.pem     # auto-provisioned remote-consumer certificate (leaf, then CA)
├── remote-key.pem      # its private key (owner-only, 0600)
├── remote-tokens       # structured credential store (owner-only, 0600)
├── enrollment-tickets  # single-use enrollment ticket hashes (owner-only, 0600)
├── guests              # who is invited to one block, with the hashes of their tickets (owner-only, 0600)
├── workload-ca.pem     # workload certificate authority
├── workload-ca.key     # its private key (owner-only, 0600)
├── workload-keys       # client keys the server admits
├── workload-org-roots/ # each organization's root certificates (owner-only)
├── org/                # organization store: sessions, panes, and their records
│                       # org/v1.scrollback/ keeps `[restore] scrollback` (0700)
├── remotes/            # credentials for each `[[remote]]` host
├── satellites/         # credentials for each `[[satellites]]` host
├── connectors/         # tunnel tokens for each `[[connector]]` relay
├── relay-cert.pem, relay-key.pem, relay-tokens  # `phux relay`
├── reports/            # local bug-report bundles (TUI C-a B, phux report)
├── chats/              # private explicit conversation records and native identity files
├── service-wrapper.sh  # `phux service install --restore` wrapper
└── workspace.json      # `--restore` archive, kept current by `--autosave`
```

- `machine-id` names the first machine to use the state directory: its host name and `/etc/machine-id` on Linux, its hardware UUID on macOS. Another machine sharing the home (a network home directory) keeps its whole state directory in `machines/<its id>/` instead, so two hosts never open one SQLite store; the server log and `phux doctor` say so. A directory without the file is adopted in place, and nothing is moved. A machine renamed after the fact is another machine: write its new id into `machine-id` to keep the shared directory. Each organization store also holds `org/<store>.lock` while a server runs, and a second server, even on another machine, refuses to start on it.
- `server.log` is the canonical server log regardless of how the server was started: the auto-spawn path redirects the daemon's stderr here, and the service unit points its log capture at the same file. `phux logs` and `phux service logs` read it; `PHUX_LOG` tees the server's structured log to an additional file without moving this one. Whenever it exceeds 8 MiB it is rolled aside to `server.log.1` (older generations shifting to `.2`, `.3`, `.4`, oldest dropped), checked at server start and again periodically for as long as the server runs -- so one very long-lived server is bounded the same as many short-lived ones. Rotation truncates the live file in place rather than replacing it, so a `tail -f` or the OS-redirected stdio a service-managed server writes through keeps working across it.
- `server-starts.log` records `<epoch> <pid> <version>` per server start. `phux doctor` counts recent entries to report a crash-loop, and compares the newest version against the running binary's to detect an upgrade the server has not picked up.
- Interactive clients write no log by default. `RUST_LOG=phux=debug phux attach` creates `client-<pid>.log`; `PHUX_LOG` selects an explicit path instead. Client logs are mode `0600`, never stderr.
- `client-crash.log` holds what the Blood terminal client said when it crashed: the kind of fault, where, and the functions it was in. Mode `0600`, at most 256 KiB, oldest first out. `phux report new` and `report-bug` take its last lines along, and those of the other logs, without the text that a crash message quotes.
- Routine full-queue terminal resyncs stay at debug level. To see them in the server log, run `phux config labs set resync-logs on` then `phux config reload`. Repeat with `off` to quiet them without a restart. Dropped broadcasts and unanswered resyncs still warn.
- `onboarding.json` records only the versioned first-use journey stage. `onboarding.lock` serializes delivery within that profile. State is best-effort: missing state starts the guidance, while unreadable, unknown, or unwritable state stays quiet and never prevents attach.
- `plugin-runs.jsonl` is the bounded run log behind `phux plugin log`: one JSON line per plugin action run (TUI keybinding, `phux config run`, the MCP tool), server hook run, or `[[startup]]` lifecycle line, with exit status, duration, and the last 4 KiB of stdout and stderr. Writers lock it while appending and compact it to the newest 100 runs once it passes 1 MiB. Recording is best effort and never fails a run.
- `plugin-startup/` holds each `[[startup]]` sidecar: `<plugin-id>/<startup-id>.log` (stdout and stderr, mode `0600`, rotated at 1 MiB with three generations), `<plugin-id>/<startup-id>.<server-pid>.pid` (so the next start can reap an orphan), and `<plugin-id>/<startup-id>/` (`PHUX_PLUGIN_STATE`, mode `0700`). `phux plugin log --startup` prints the log tail.
- `remote-cert.pem` / `remote-key.pem` are the TLS pair auto-provisioned for remote consumers: issued by the workload CA (`workload-ca.pem`), the certificate file holding the leaf then the CA, or self-signed when provisioned before that. `PHUX_WS_TLS_CERT` / `PHUX_WS_TLS_KEY` substitute an operator-supplied pair. A complete pair is never regenerated (`phux workload authority --rotate` replaces it on purpose), so the pinned fingerprint stays stable -- which also means its subjectAltName set is fixed at generation; `phux doctor` reports whether it names the address phux advertises, and (`remote-cert-chain`) whether an auto-provisioned leaf still fails to chain to the workload CA, which blocks phone QR enrollment.
- `remote-tokens` is the versioned verifier-only credential store the server reads and `phux pair`, `phux pair rotate`, and `phux pair revoke` update under an exclusive lock on its owner-controlled, non-group/world-writable parent directory, re-checked after locking so a replaced directory cannot split concurrent writers (a `.remote-tokens.lock` left by an older binary is ignored). Store commits use a synced temporary file and atomic rename. The store must be a regular, non-symlink file of at most 4 MiB owned by the effective user with no group/world permissions, in a directory only that user can change; an integrity failure denies authentication. `PHUX_WS_TOKENS` moves it without weakening those checks. A store of legacy anonymous token lines is refused: remove it and pair again.
- `enrollment-tickets` holds the SHA-256 of each single-use ticket `phux pair --enroll` minted (never the ticket), with the scope and lifetime the credential it enrolls gets; the first redemption consumes it. It sits beside the workload registry and moves with `PHUX_WORKLOAD_KEYS`. `guests` does the same for `phux pair --only`, and keeps who it was for as long as their credential lasts.
- `workload-ca.pem` / `workload-ca.key` are the authority that issues client certificates and the auto-provisioned server leaf; `workload-keys` is the registry of client keys it admits. `PHUX_WORKLOAD_CA`, `PHUX_WORKLOAD_CA_KEY` and `PHUX_WORKLOAD_KEYS` move them.
- `org/` is what the server keeps across a restart. The profile's own socket uses `org/v1.sqlite3`; any other socket uses `org/sockets/<escaped socket path>.v1.sqlite3`. SQLite keeps `-wal` and `-shm` files beside each. Before phux changes a store's schema it copies the store to `org/backups/<store file name>/` (`backups/` beside any other store, `work/` included); a copy can hold secrets, such as launch environments, and phux never deletes it.
- `remotes/` holds, per host, the bearer token `<name>.token` and the enrolled client identity `<name>.client.<digest>.pem` and `.key`. `satellites/` holds a hub's `<name>.token` files. `connectors/` holds the owner-only tunnel token `phux relay connect` wrote for each relay, `<host>-<port>.token`.
- `relay-cert.pem`, `relay-key.pem` and `relay-tokens` (the route-token store) belong to `phux relay`. They are not profile-scoped: always `$XDG_STATE_HOME/phux`.
- `workload-org-roots/` holds `<org>.pem`, the root certificates `phux workload sync-managed` was handed for that organization, mode `0600` in a `0700` directory. A paired listener trusts them beside the workload CA and re-reads them when they change. It sits beside the workload registry and moves with `PHUX_WORKLOAD_KEYS`.
- `audit/` holds the `phux.audit/v1` log (`audit.jsonl`, rotated at 64 MiB to `audit.jsonl.1`..`.4`), its ed25519 signing key `audit-key` (owner-only, `0600`) and the public half `audit-key.pub`. The server appends one hash-chained, signed record per decision; `phux audit tail` and `phux audit verify` read it with no server. See [Audit log](../security.md#audit-log).
- `reports/` holds local bug-report bundles written by the TUI `report-bug` action (`C-a B`) and by `phux report new`. Each subdirectory is one report (session, pane, version, log tails, optional screen dump, and a `report.md` an agent can open). `latest` points at the newest; `phux report` lists them and `phux report show` prints one.
- `service-wrapper.sh` and `workspace.json` exist only under `phux service install --restore`. The wrapper starts `phux server --autosave workspace.json` and saves once more on stop. The server restores the archive on a fresh start and rewrites it (owner-only, `0600`) through a synced `workspace.json.autosave.tmp` and an atomic rename a few seconds after the workspace changes, so a crash or power loss leaves the latest layout. An archive that fails to restore is copied to `workspace.json.unrestored` first.

## Server bundle (macOS)

The install script and `phux update` keep the signed server app under `~/Library/Application Support/sh.phux/Server`: `Versions/<release>/phux Server.app` and `Versions/Current`, a symlink to the release in use. `<release>` is `vX.Y.Z`, or `<channel>.<commit>` on the next and blood channels. The previous release is kept for `phux update --rollback`; older ones are removed. Servers start through `Versions/Current` when it holds the same build as the CLI, so macOS privacy grants survive updates ([macOS permissions](../install.md#macos-permissions)). It is not profile-scoped: a development build never runs it.

## Decided: not built

A `server.pid` file and a `journal/` directory of per-pane PTY output for crash recovery are decided: not built. Neither path exists today; a crash loses every pane's scrollback. The `EVENT` stream is a separate, memory-bounded journal that carries no PTY bytes. Workspace archives are written only where `phux archive export` or `phux server --autosave` is pointed.

## Plugin packages and state

Installed packages live under `$XDG_DATA_HOME/phux/plugins`, falling back to `~/.local/share/phux/plugins`. This data path is not profile-suffixed: development tests must isolate config and data roots as well as selecting a private runtime/state profile.

- `revisions/<encoded-plugin-id>/<content-digest>/` retains immutable code. Updates publish a new address; existing processes keep their old code. Linked developer packages remain explicitly mutable.
- `plugins.lock` records exact source and built-content evidence. `phux plugin restore` uses retained content or verifies reconstruction; it never substitutes latest for missing locked content. V1 adoption and unavailable-content failures are described in [Plugins](../plugins.md).
- An interrupted package publication keeps its private recovery journal. The next package writer reconciles it under the writer lock; concurrent config/lock edits are refused rather than overwritten. Do not delete retained code or journals to clear a diagnostic.

Persistent data is separate from those code trees:

- `$XDG_STATE_HOME/<profile-dir>/plugin-state/<encoded-plugin-id>/` is the package's stable `PHUX_PLUGIN_STATE` for actions and owned panes. Identity encoding preserves case and punctuation without directory-name collisions. Preferences and archives survive code update, restore and disable.
- Startup sidecars retain their existing `plugin-startup/<plugin-id>/<startup-id>/` state directory for compatibility. `PHUX_PLUGIN_STATE_ROOT` also names the stable package root above; explicit plugin-specific overrides remain honored.
- `plugin-activation.json` in the profile state directory is bounded local observation evidence, not configuration or authority. Readers verify the live local server incarnation, peer, socket identity, source and freshness. A saved report without a matching live observer is unknown, not healthy.
- Each `stdio-v1` invocation owns a unique private OS-temporary presentation directory, exposed as hello's `invocation_path` and `PHUX_PLUGIN_INVOCATION`. Only its own declared panes receive that path. It carries presentation data, never authority; the owner cleans it after invocation retirement. It is not a substitute for persistent plugin state.
