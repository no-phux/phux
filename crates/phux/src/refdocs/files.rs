//! The generated file-locations reference. Every rule is symbolic
//! (`$XDG_STATE_HOME/phux/server.log`) so the page is byte-idempotent across
//! machines; tests pin each rule to its resolver function.

use super::Page;

mod plugins;

/// Render `docs/reference/files.md`.
#[allow(
    clippy::too_many_lines,
    reason = "the file reference is one generated page; splitting it would obscure its source order"
)]
pub(crate) fn page() -> Page {
    let mut body = String::from(
        "phux splits its files across the XDG base directories: \
         config (hand-written, follows you between machines), data \
         (installed packages), runtime (expected to disappear on reboot), \
         and state (survives across runs but is not config). Paths below are \
         symbolic; each rule \
         names its fallback when the environment variable is unset.\n\n\
         ## Profiles\n\n\
         Every runtime and state path carries the active **profile**, so a \
         development build cannot touch the installed build's socket, \
         sessions, or logs. The profile is `$PHUX_PROFILE` when \
         set; otherwise `dev` for a binary that is not an installed release \
         (a debug build, or one under a Cargo `target/` directory); \
         otherwise `default`.\n\n\
         The `default` profile is unsuffixed — `phux` — so paths created by \
         earlier releases stay valid. Any other profile suffixes the \
         directory name: `phux-dev`, `phux-<name>`. Below, `<profile-dir>` \
         means `phux` or `phux-<profile>` accordingly. `phux doctor` reports \
         the resolved profile.\n\n\
         ## Socket\n\n\
         The Unix domain socket every consumer dials and the server \
         binds:\n\n\
         1. `$PHUX_SOCKET` if set (an explicit `--socket` flag still \
            overrides it);\n\
         2. `$XDG_RUNTIME_DIR/<profile-dir>/phux.sock` if `XDG_RUNTIME_DIR` \
            is set;\n\
         3. `/run/user/<uid>/<profile-dir>/phux.sock` if `XDG_RUNTIME_DIR` \
            is unset and that login runtime directory exists and is owned \
            by this user (sessions such as Tailscale SSH or cron that omit \
            the variable still reach the systemd `--user` server);\n\
         4. `/tmp/phux-<user>[-<profile>]/phux.sock` otherwise.\n\n\
         The parent directory is created mode `0700`. Its sibling \
         `spawn.lock` serialises auto-spawn so concurrent invocations elect \
         one server rather than racing to bind.\n\n\
         A socket file whose server has died is *stale*, not a server: \
         liveness is established by connecting, never by the file existing. \
         A stale entry is removed and a server started, so an uncleanly \
         killed server cannot wedge later invocations.\n\n\
         ## Config\n\n\
         `$XDG_CONFIG_HOME/phux/config.toml`, falling back to \
         `~/.config/phux/config.toml` when `XDG_CONFIG_HOME` is unset. \
         A missing config file is not an error (the embedded defaults \
         apply); there is no global config-path flag — set \
         `XDG_CONFIG_HOME` to isolate configuration for a test or an \
         alternate environment. `phux config path` prints the resolved \
         path.\n\n\
         Beside `config.toml`, `ops.env` holds the ideas-capture \
         credentials `phux idea` reads: `PHUX_IDEAS_KEY_ID` (the key id) \
         and `PHUX_IDEAS_KEY` (64 hex characters, the 32-byte HMAC \
         secret). The secret is never printed. The file is not \
         `config.toml` and is never committed.\n\n\
         Beside it, `known-authorities` holds the certificate authority \
         each paired server's leaf was issued by, one line per server \
         keyed by the `[[remote]]` entry's `cert-fingerprint`. \
        Pairing writes it (`phux host add`, `--code`); a \
         connection never does. A server presenting another \
         CA is refused. Delete a line to forget a pin.\n\n\
         ## State\n\n\
         The state directory is `$XDG_STATE_HOME/<profile-dir>`, falling \
         back to `~/.local/state/<profile-dir>` when `XDG_STATE_HOME` is \
         unset or empty:\n\n\
         ```\n\
         $XDG_STATE_HOME/<profile-dir>/\n\
         ├── server.log          # the ONE server log, both spawn paths\n\
         ├── server.log.1..4     # older generations, rotated while live\n\
         ├── server-starts.log   # one line per server start (crash-loop check)\n\
         ├── audit/              # signed audit log, its rotations, and its key (0700)\n\
         ├── client-<pid>.log    # per-pid interactive-client log\n\
         ├── onboarding.json     # versioned first-use journey progress\n\
         ├── onboarding.lock     # serializes first-use moment delivery\n\
         ├── plugin-runs.jsonl   # recent plugin action/hook/startup runs (phux plugin log)\n\
         ├── plugin-startup/     # [[startup]] sidecar logs, pidfiles, and state\n\
         ├── remote-cert.pem     # auto-provisioned remote-consumer certificate (leaf, then CA)\n\
         ├── remote-key.pem      # its private key (owner-only, 0600)\n\
         ├── remote-tokens       # structured credential store (owner-only, 0600)\n\
         ├── enrollment-tickets  # single-use enrollment ticket hashes (owner-only, 0600)\n\
         ├── workload-ca.pem     # workload certificate authority\n\
         ├── workload-ca.key     # its private key (owner-only, 0600)\n\
         ├── workload-keys       # client keys the server admits\n\
         ├── workload-org-roots/ # each organization's root certificates (owner-only)\n\
         ├── org/                # organization store: sessions, panes, and their records\n\
         │                       # org/v1.scrollback/ keeps `[restore] scrollback` (0700)\n\
         ├── remotes/            # credentials for each `[[remote]]` host\n\
         ├── satellites/         # credentials for each `[[satellites]]` host\n\
         ├── connectors/         # tunnel tokens for each `[[connector]]` relay\n\
         ├── relay-cert.pem, relay-key.pem, relay-tokens  # `phux relay`\n\
         ├── reports/            # local bug-report bundles (TUI C-a B, phux report)\n\
         ├── chats/              # private explicit conversation records and native identity files\n\
         ├── ideas/              # phux idea spool, one file per unsent capture\n\
         ├── service-wrapper.sh  # `phux service install --restore` wrapper\n\
         └── workspace.json      # `--restore` archive, kept current by `--autosave`\n\
         ```\n\n\
         - `server.log` is the canonical server log regardless of how \
           the server was started: the auto-spawn path redirects the \
           daemon's stderr here, and the service unit points its log \
           capture at the same file. `phux logs` and `phux service \
           logs` read it; `PHUX_LOG` tees the server's structured log \
           to an additional file without moving this one. Whenever it \
           exceeds 8 MiB it is rolled aside to `server.log.1` (older \
           generations shifting to `.2`, `.3`, `.4`, oldest dropped), \
           checked at server start and again periodically for as long \
           as the server runs -- so one very long-lived server is \
           bounded the same as many short-lived ones. Rotation \
           truncates the live file in place rather than replacing it, \
           so a `tail -f` or the OS-redirected stdio a service-managed \
           server writes through keeps working across it.\n\
         - `server-starts.log` records `<epoch> <pid> <version>` per \
           server start. `phux doctor` counts recent entries to report a \
           crash-loop, and compares the newest version against the \
           running binary's to detect an upgrade the server has not \
           picked up.\n\
         - `client-<pid>.log` is where an interactive client writes its \
           trace — the TUI owns the alt screen, so the client never \
           logs to stderr. `PHUX_LOG` redirects it. Log files are \
           created mode `0600`.\n\
         - `onboarding.json` records only the versioned first-use journey \
           stage. `onboarding.lock` serializes delivery within that profile. \
           State is best-effort: missing state starts the guidance, while \
           unreadable, unknown, or unwritable state stays quiet and never \
           prevents attach.\n\
         - `plugin-runs.jsonl` is the bounded run log behind `phux \
           plugin log`: one JSON line per plugin action run (TUI \
           keybinding, `phux config run`, the MCP tool), server hook \
           run, or `[[startup]]` lifecycle line, with exit status, \
           duration, and the last 4 KiB of stdout and stderr. Writers \
           lock it while appending and compact it to the newest 100 \
           runs once it passes 1 MiB. Recording is best effort and \
           never fails a run.\n\
         - `plugin-startup/` holds each `[[startup]]` sidecar: \
           `<plugin-id>/<startup-id>.log` (stdout and stderr, mode \
           `0600`, rotated at 1 MiB with three generations), \
           `<plugin-id>/<startup-id>.<server-pid>.pid` (so the next start can reap \
           an orphan), and `<plugin-id>/<startup-id>/` (`PHUX_PLUGIN_STATE`, \
           mode `0700`). `phux plugin log --startup` prints the log tail.\n\
         - `remote-cert.pem` / `remote-key.pem` are the TLS pair \
           auto-provisioned for remote consumers: issued by \
           the workload CA (`workload-ca.pem`), the certificate file \
           holding the leaf then the CA, or self-signed when \
           provisioned before that. `PHUX_WS_TLS_CERT` / \
           `PHUX_WS_TLS_KEY` substitute an operator-supplied pair. A \
           complete pair is never regenerated (`phux workload authority \
           --rotate` replaces it on purpose), so the pinned fingerprint \
           stays stable -- which \
           also means its subjectAltName set is fixed at generation; \
          `phux doctor` reports whether it names the \
           address phux advertises, and (`remote-cert-chain`) whether an auto-provisioned leaf still fails to chain to the workload CA, which blocks phone QR enrollment.\n\
         - `remote-tokens` is the versioned verifier-only credential store \
           the server reads and `phux pair`, `phux pair rotate`, and `phux \
           pair revoke` update under an exclusive lock on its \
           owner-controlled, non-group/world-writable parent directory, \
           re-checked after locking so a replaced directory cannot split \
           concurrent writers (a `.remote-tokens.lock` left by an older \
           binary is ignored). Store commits use a synced temporary file \
           and atomic rename. The store must be a regular, non-symlink file \
           of at most 4 MiB owned by the effective user with no \
           group/world permissions, in a directory only that user can \
           change; an integrity failure denies authentication. `PHUX_WS_TOKENS` moves it without weakening those \
           checks. A store of legacy anonymous token lines is refused: \
          remove it and pair again.\n\
         - `enrollment-tickets` holds the SHA-256 of each single-use \
           ticket `phux pair --enroll` minted (never the ticket), with \
           the scope and lifetime the credential it enrolls gets; the \
           first redemption consumes it. It sits beside the \
           workload registry and moves with `PHUX_WORKLOAD_KEYS`.\n\
         - `workload-ca.pem` / `workload-ca.key` are the authority that issues \
           client certificates and the auto-provisioned server leaf; \
           `workload-keys` is the registry of client keys it admits. \
           `PHUX_WORKLOAD_CA`, `PHUX_WORKLOAD_CA_KEY` and \
           `PHUX_WORKLOAD_KEYS` move them.\n\
         - `org/` is what the server keeps across a restart. The profile's own \
           socket uses `org/v1.sqlite3`; any other socket uses \
           `org/sockets/<escaped socket path>.v1.sqlite3`. SQLite keeps `-wal` \
           and `-shm` files beside each.\n\
         - `remotes/` holds, per host, the bearer token `<name>.token` and the \
           enrolled client identity `<name>.client.<digest>.pem` and `.key`. \
           `satellites/` holds a hub's `<name>.token` files. `connectors/` holds \
           the owner-only tunnel token `phux relay connect` wrote for each relay, \
           `<host>-<port>.token`.\n\
         - `relay-cert.pem`, `relay-key.pem` and `relay-tokens` (the route-token \
           store) belong to `phux relay`. They are not profile-scoped: always \
           `$XDG_STATE_HOME/phux`.\n\
         - `workload-org-roots/` holds `<org>.pem`, the root \
           certificates `phux workload sync-managed` was handed for that \
           organization, mode `0600` in a `0700` directory. A paired \
           listener trusts them beside the workload CA and re-reads them \
           when they change. It sits beside the workload registry and \
           moves with `PHUX_WORKLOAD_KEYS`.\n\
         - `ideas/` is the `phux idea` spool (`ideas/spool/`, one file per \
           idea that does not yet have a 2xx). The file keeps the \
           idempotency key. A network failure leaves it; the next \
           `phux idea` sends those same bytes. A 2xx removes it.\n\
         - `audit/` holds the `phux.audit/v1` log (`audit.jsonl`, rotated \
           at 64 MiB to `audit.jsonl.1`..`.4`), its ed25519 signing key \
           `audit-key` (owner-only, `0600`) and the public half \
           `audit-key.pub`. The server appends one hash-chained, signed \
           record per decision; `phux audit tail` and `phux audit verify` \
           read it with no server. See [Audit log](../security.md#audit-log).\n\
         - `reports/` holds local bug-report bundles written by the TUI \
           `report-bug` action (`C-a B`) and by `phux report new`. Each \
           subdirectory is one report (session, pane, version, log tails, \
           optional screen dump, and a `report.md` an agent can open). \
           `latest` points at the newest; `phux report` lists them and \
           `phux report show` prints one.\n\
         - `service-wrapper.sh` and `workspace.json` exist only under \
           `phux service install --restore`. The wrapper starts `phux \
           server --autosave workspace.json` and saves once more on stop. \
           The server restores the archive on a fresh start and rewrites \
           it (owner-only, `0600`) through a synced \
           `workspace.json.autosave.tmp` and an atomic rename a few \
           seconds after the workspace changes, so a crash or power loss \
           leaves the latest layout. An archive that fails to \
           restore is copied to `workspace.json.unrestored` first.\n\n\
         ## Server bundle (macOS)\n\n\
         The install script and `phux update` keep the signed server app \
         under `~/Library/Application Support/sh.phux/Server`: \
         `Versions/<release>/phux Server.app` and `Versions/Current`, a \
         symlink to the release in use. The previous release is kept for \
         `phux update --rollback`; older ones are removed. Servers start \
         through `Versions/Current` when it holds the same build as the \
         CLI, so macOS privacy grants survive updates \
         ([macOS permissions](../install.md#macos-permissions)). It is not \
         profile-scoped: a development build never runs it.\n\n\
         ## Decided: not built\n\n\
         A `server.pid` file and a `journal/` directory of per-pane PTY \
         output for crash recovery are decided: not built. \
         Neither path exists today; a crash loses every pane's \
         scrollback. The `EVENT` stream is a separate, memory-bounded \
         journal that carries no PTY bytes. Workspace \
         archives are written only where `phux archive export` or \
         `phux server --autosave` is pointed.\n",
    );

    body.push('\n');
    body.push_str(plugins::section());
    Page {
        file: "files.md",
        title: "File locations",
        summary: "The symbolic path rule for every file phux reads or \
                  writes: socket, config, logs, TLS material, tokens, \
                  bug reports, and the ideas spool.",
        lede: "Where phux keeps its socket, config, state, logs, and credentials.",
        body,
    }
}

#[cfg(test)]
mod tests {

    /// Each documented rule ends the output of the function that resolves it.
    /// The state directory's name is resolved, since it carries the active profile
    /// (ADR-0080; a debug build resolves `dev`).
    #[test]
    fn path_rules_pin_the_resolving_functions() {
        let ends_with = |path: &std::path::Path, suffix: &str| {
            let rendered = path.display().to_string();
            assert!(
                rendered.ends_with(suffix),
                "documented rule drifted: {rendered} does not end with {suffix}"
            );
        };
        let state = phux_config::instance::state_dir();
        let state_leaf = state
            .file_name()
            .expect("the state dir always has a final component")
            .to_string_lossy()
            .into_owned();

        ends_with(
            &phux_config::instance::server_log_path(),
            &format!("{state_leaf}/server.log"),
        );
        ends_with(
            &phux_server::telemetry::default_client_log_path(),
            &format!("{state_leaf}/client-{}.log", std::process::id()),
        );
        ends_with(&phux_config::loader::config_path(), "phux/config.toml");
        ends_with(
            &phux_server::transport::tls::default_cert_path(),
            &format!("{state_leaf}/remote-cert.pem"),
        );
        ends_with(
            &phux_server::transport::tls::default_key_path(),
            &format!("{state_leaf}/remote-key.pem"),
        );
        ends_with(
            &phux_server::auth::default_token_store_path(),
            &format!("{state_leaf}/remote-tokens"),
        );
        ends_with(
            &phux_plugin::run_log::default_path(),
            &format!("{state_leaf}/plugin-runs.jsonl"),
        );
        ends_with(
            &phux_config::plugin::installed_dir().expect("plugin data root"),
            "phux/plugins",
        );
        let plugin = "example:Case";
        ends_with(
            &phux_plugin::paths::default_plugin_state_dir(plugin),
            &format!(
                "{state_leaf}/plugin-state/{}",
                phux_plugin::paths::identity_component(plugin)
            ),
        );
        ends_with(
            &phux_config::instance::reports_dir(),
            &format!("{state_leaf}/reports"),
        );
        ends_with(
            &crate::commands::idea::ideas_spool_dir(),
            &format!("{state_leaf}/ideas/spool"),
        );
        ends_with(&crate::commands::idea::ops_env_path(), "phux/ops.env");
        // `$PHUX_SOCKET` overrides the whole path, so the shape holds
        // only when the variable is unset (as it is in the test runner;
        // guarded so an operator's environment cannot fail the suite).
        if std::env::var_os("PHUX_SOCKET").is_none() {
            ends_with(&phux_config::socket::default_socket_path(), "/phux.sock");
        }
    }
}
