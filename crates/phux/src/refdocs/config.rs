//! The generated config reference: a section index, a scalar-key defaults
//! table, and the annotated `default.toml` verbatim. Tests pin [`SECTIONS`] to
//! the schema's key set and the table (walked from `Config::default()`) to the
//! embedded `default.toml`.

use phux_config::DEFAULT_CONFIG_TOML;

use super::Page;

/// One top-level section of the config schema, as the reference lists it.
struct Section {
    /// serde key of the top-level [`phux_config::Config`] field — what
    /// the key-set test compares against.
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "read only by the key-set coverage test")
    )]
    key: &'static str,
    /// The TOML header as a user writes it (`[defaults]`, `[[remote]]`).
    header: &'static str,
    /// One-line summary for the section index.
    summary: &'static str,
}

/// Every top-level `config.toml` section, in schema order; pinned by
/// `sections_cover_the_whole_schema`.
const SECTIONS: &[Section] = &[
    Section {
        key: "defaults",
        header: "[defaults]",
        summary: "Server-wide defaults: shell, `TERM`, scrollback depth, \
                  mouse tracking, spawn-time cwd policy, session naming, \
                  multi-view window sizing.",
    },
    Section {
        key: "keybindings",
        header: "[keybindings]",
        summary: "Prefix chord, the prefix-table and global binding maps, \
                  and the which-key popup knobs.",
    },
    Section {
        key: "status",
        header: "[status]",
        summary: "Status-bar composition: widget lists for the left, \
                  center, and right slots, plus which outer-terminal row \
                  the bar reserves.",
    },
    Section {
        key: "sidebar",
        header: "[sidebar]",
        summary: "The window sidebar: enabled by default; width defaults to \
                  20 columns, 0 adapts to 28–40; position chooses \
                  the docking edge.",
    },
    Section {
        key: "chrome",
        header: "[chrome]",
        summary: "Responsive-chrome breakpoints: the column and row counts \
                  at which overlays go full-bleed and the sidebar yields \
                  its columns back to the panes.",
    },
    Section {
        key: "notifications",
        header: "[notifications]",
        summary: "Agent notifications the TUI posts when an agent blocks \
                  or finishes: delivery mode (terminal OSC, system, bell, \
                  off), the OSC dialect, per-event toggles, focus \
                  suppression, and sound.",
    },
    Section {
        key: "hooks",
        header: "[[hooks.<event>]]",
        summary: "Event hooks: per event name, an array of `when` \
                  predicates each paired with an action to run on match.",
    },
    Section {
        key: "plugins",
        header: "[[plugins]]",
        summary: "Declarative plugin manifests composed into this config; \
                  each entry names a `phux-plugin.toml` path and an \
                  enabled flag.",
    },
    Section {
        key: "builtin-plugins",
        header: "[builtin-plugins]",
        summary: "First-party plugins compiled into phux, on or off by \
                  short name (`phux plugin enable NAME`); `phux config \
                  check` warns about a name phux does not ship, which loads \
                  nothing.",
    },
    Section {
        key: "satellites",
        header: "[[satellites]]",
        summary: "Federation satellites a hub routes to: name, endpoint, \
                  token-file path, certificate pin, the client \
                  certificate a paired satellite requires, and an optional \
                  `color` like `[[remote]]`'s.",
    },
    Section {
        key: "connector",
        header: "[[connector]]",
        summary: "Outbound relay links this server supervises: relay \
                  endpoint, token-file path, and certificate pin.",
    },
    Section {
        key: "uplink",
        header: "[[uplink]]",
        summary: "Hubs this server dials out to as a satellite, written by \
                  `phux host join`: satellite name, hub endpoint, the hub's \
                  CA pin, the enrolled identity's paths, and `link` \
                  (`full`, `mail-only`, or `share-only`).",
    },
    Section {
        key: "share",
        header: "[share]",
        summary: "Share folders this hub serves. `enabled` is on unless set \
                  false, which refuses the share channel. Each \
                  `[[share.entries]]` folder needs `name` and `path`. \
                  `joined` is `rw` (the default), `ro`, or `none`: the \
                  access a full join receives. `exclude` drops named \
                  machines from that implicit grant. An empty list exposes \
                  nothing.",
    },
    Section {
        key: "mirrors",
        header: "[[mirrors]]",
        summary: "Displays and windows a 1.x server keeps mirrored. In 2.0 \
                  it is `phux spawn --window screen`.",
    },
    Section {
        key: "producers",
        header: "[[producers]]",
        summary: "Commands kept running as document producers, each in its \
                  own `producer-*` session, restarted with backoff and \
                  live-reloaded.",
    },
    Section {
        key: "remote",
        header: "[[remote]]",
        summary: "Remote phux servers this machine attaches to, written by \
                  `phux host add` and resolved by `phux attach <name>`; \
                  `color` overrides a host's automatic colour.",
    },
    Section {
        key: "host",
        header: "[host]",
        summary: "This machine as clients draw it: `color` overrides its \
                  automatic colour (`phux host color --local`).",
    },
    Section {
        key: "projects",
        header: "[[projects]]",
        summary: "Named projects `phux project open <name>` resolves: a \
                  checkout path and an optional out-of-repo recipe.",
    },
    Section {
        key: "sessions",
        header: "[[sessions]]",
        summary: "A colour for a session by name, drawn beside it in the \
                  sidebar: `color` is one of the host palette's ids.",
    },
    Section {
        key: "icons",
        header: "[[icons]]",
        summary: "An icon drawn before a pane's name, by foreground \
                  `process` or `cwd` glob; a program-set icon comes first.",
    },
    Section {
        key: "theme",
        header: "[theme]",
        summary: "Free-form color slots (`slot = \"color\"`) consumed by \
                  the renderer.",
    },
    Section {
        key: "experimental",
        header: "[experimental]",
        summary: "Superseded by `[labs]`; `predictive-echo` here is still \
                  read when `[labs]` leaves it unset.",
    },
    Section {
        key: "developer",
        header: "[developer]",
        summary: "Developer mode: `mode = true` turns on observability for \
                  working on phux, such as the desktop app's performance overlay. Labs \
                  never depend on it.",
    },
    Section {
        key: "labs",
        header: "[labs]",
        summary: "Feature flags by lab id (`phux config labs list`), read \
                  by the server and every client; an absent id is the \
                  lab's default, and a retired id still loads.",
    },
    Section {
        key: "policy",
        header: "[policy]",
        summary: "The authorization posture read at server start: `local` \
                  (owner socket only) or `paired` (workload mTLS, scope \
                  ceilings enforced at dispatch).",
    },
    Section {
        key: "plugin-settings",
        header: "[plugin-settings]",
        summary: "What a plugin wants to know from you, in a table named by \
                  its id: `[plugin-settings.\"com.phux.browser\"]`. Only the \
                  plugin reads it, so its page says what may stand there.",
    },
    Section {
        key: "browser",
        header: "[browser]",
        summary: "A certificate that browsers trust, beside the one that \
                  paired devices know: `certificate = \"tailscale\"`, or \
                  the paths of two PEM files as `certificate` and `key`.",
    },
    Section {
        key: "audit",
        header: "[audit]",
        summary: "How the server writes its signed audit log: `reads` is \
                  `summary` (default, folds local owner reads into one \
                  `command.summary` record per minute) or `full` (one record \
                  per read).",
    },
    Section {
        key: "voice",
        header: "[voice]",
        summary: "The server-side transcriber behind `TRANSCRIBE`: an argv \
                  that turns an uploaded clip into text for a paste.",
    },
    Section {
        key: "iroh",
        header: "[iroh]",
        summary: "Direct device-to-device connections: `enabled` lets paired \
                  devices dial this server by its iroh endpoint id \
                  (`phux pair --iroh`); `relays` names your own iroh relays in place of n0's.",
    },
    Section {
        key: "organize",
        header: "[organize]",
        summary: "Who judges where panes belong, on a 1.x server: \
                  repository matching, or `TypeSafe`'s Jev with `jev = true`.",
    },
    Section {
        key: "update",
        header: "[update]",
        summary: "The terminal UI's background release check: `check = false` \
                  stops it looking for a newer phux while a client is attached, \
                  and the Blood desktop app from looking once a day.",
    },
    Section {
        key: "restore",
        header: "[restore]",
        summary: "Whether a starting server relaunches the panes the last \
                  server stop ended, as `phux restore` does by hand, and \
                  the `[[restore.program]]` commands a relaunch may resume \
                  a program with.",
    },
    Section {
        key: "forward",
        header: "[forward]",
        summary: "What `phux forward` may reach from this server: whether \
                  it serves TCP forwarding at all, the targets a client \
                  may reach besides the server's own loopback, and whether \
                  it brokers ssh-agent requests from its panes.",
    },
    Section {
        key: "lua",
        header: "[lua]",
        summary: "The Rex-compatible Lua file whose actions and keys the \
                  terminal client loads, and which `phux lua` checks and \
                  runs; see docs/lua.md.",
    },
    Section {
        key: "rune",
        header: "[rune]",
        summary: "Settings the desktop app reads at launch; a key set \
                  here wins over the choice saved in the app.",
    },
    Section {
        key: "limits",
        header: "[limits]",
        summary: "Server-enforced ceilings that are not a per-pane spawn \
                  default: the largest L3 metadata value the server stores \
                  at one key.",
    },
];

/// Collect every scalar leaf of `value` as `(dotted-key, TOML literal)`;
/// arrays are composition, shown in the TOML block instead.
fn scalar_rows(value: &toml::Value, path: &str, rows: &mut Vec<(String, String)>) {
    match value {
        toml::Value::Table(table) => {
            for (key, child) in table {
                let child_path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                scalar_rows(child, &child_path, rows);
            }
        }
        toml::Value::Array(_) => {}
        scalar => rows.push((path.to_owned(), scalar.to_string())),
    }
}

/// Keys whose shipped state is a documented "unset": serde omits a `None`,
/// so these rows restore the key. Guarded by
/// `tristate_keys_are_really_unset_in_the_schema`.
const TRISTATE_ROWS: &[(&str, &str)] = &[
    (
        "defaults.browser",
        "unset — the Chrome or Chromium that is found. An argv: `chrome`, \
         `chromium` or a path, then its arguments",
    ),
    (
        "defaults.browser-shim",
        "unset — on when the server has no screen (not macOS, and neither \
         `DISPLAY` nor `WAYLAND_DISPLAY` set) and was given no `BROWSER`, off \
         otherwise. `true` / \
         `false` force it",
    ),
    (
        "experimental.predictive-echo",
        "unset — deprecated: read only when `labs.predictive-echo` is unset",
    ),
    (
        "labs.predictive-echo",
        "unset — the app only: on for another machine's terminals on the \
         desktop, off on the phone. `true` / `false` force it",
    ),
    (
        "labs.opencode-timeline",
        "unset — on. `false` hides OpenCode conversations in the app on desktop and phone",
    ),
    (
        "labs.opencode-auto-view",
        "unset — off. `true` switches a shown terminal to a new OpenCode conversation \
         automatically and requires `labs.opencode-timeline`",
    ),
    (
        "labs.plugin-ui",
        "unset — off. `true` runs plugins' `[ui]` scripts in a desktop app \
         build with the `plugin-ui` feature",
    ),
    (
        "labs.bypane-companion",
        "unset — off. `true` shows a shortcut between bypane and its launch pane in \
         the app's phone layout",
    ),
    (
        "labs.flood-screens",
        "unset — off. `true` has the app follow a flooding pane as screens, then \
         restore its history once output stops",
    ),
    ("labs.resync-logs", "does nothing since phux 2.0"),
    ("labs.block-model", "does nothing since phux 2.0"),
    (
        "policy.mode",
        "unset — `local`, and a configured remote listener, relay connector, \
         or workload authority location refuses to start the server. \
         `local` admits the owner socket only; `paired` requires an enrolled \
         workload certificate on every TLS connection",
    ),
    (
        "voice.transcriber",
        "unset — `TRANSCRIBE` is refused with a remedy. An argv; `{path}` is \
         replaced by the uploaded clip's path and stdout is the transcript",
    ),
    (
        "voice.timeout-secs",
        "unset — 30. Seconds before the transcriber is killed and the \
         request refused",
    ),
    (
        "organize.jev-key-command",
        "unset — `TYPESAFE_API_KEY` only. An argv whose trimmed stdout is \
         the key, run when `jev = true` and the variable is unset",
    ),
];

/// The scalar knobs of the schema defaults, walked from `Config::default()`
/// (the parsed file would leak binding maps and widget lists as keys).
#[allow(
    clippy::expect_used,
    reason = "serializing the schema's own Default cannot fail, and a panic \
              here fails every refdocs test loudly rather than publishing a \
              page with an empty table"
)]
fn default_scalar_rows() -> Vec<(String, String)> {
    let defaults = toml::Value::try_from(phux_config::Config::default())
        .expect("Config::default() serializes to TOML");
    let mut rows = Vec::new();
    scalar_rows(&defaults, "", &mut rows);
    rows
}

/// The rendered `| Key | Default |` cells. Kept apart from
/// [`default_scalar_rows`], which stays the raw serialized values the
/// agreement test compares.
fn rendered_scalar_rows() -> Vec<(String, String)> {
    // Serialized defaults render as code; tri-state rows are prose with their
    // own code spans.
    let mut rows: Vec<(String, String)> = default_scalar_rows()
        .into_iter()
        .map(|(key, value)| (key, format!("`{value}`")))
        .collect();
    rows.extend(
        TRISTATE_ROWS
            .iter()
            .map(|(key, meaning)| ((*key).to_owned(), (*meaning).to_owned())),
    );
    // `scalar_rows` walks a `toml::Value::Table`, which is already sorted, so
    // the appended rows are the only ones out of place. Sorting the whole list
    // keeps the page's one ordering rule ("alphabetical by key") true.
    rows.sort_by(|(a, _), (b, _)| a.cmp(b));
    rows
}

/// Render `docs/reference/config.md`.
pub(crate) fn page() -> Page {
    use std::fmt::Write as _;

    let mut body = String::from(
        "The configuration surface of `~/.config/phux/config.toml`. The \
         loader layers your file on top of the annotated defaults shown \
         at the bottom of this page: every key you set wins, everything \
         you omit keeps tracking the shipped default. Scaffold a starter \
         file with `phux config init`, validate yours with \
         `phux config check`, and inspect the effective merged result \
         with `phux config show`.\n\n\
         ## Sections\n\n\
         | Section | Contents |\n\
         |---|---|\n",
    );
    for section in SECTIONS {
        let Section {
            header, summary, ..
        } = section;
        let _ = writeln!(body, "| `{header}` | {summary} |");
    }

    body.push_str(
        "\n## Scalar keys\n\n\
         Every scalar knob with its shipped default, serialized from the \
         schema itself, plus the tri-state knobs whose shipped state is \
         *unset* and whose unset meaning is spelled out in place of a \
         value. Keys that are simply absent by default (`defaults.shell`, \
         `defaults.spawn-on-attach`) and composite keys — widget lists, \
         binding tables, hook and registry arrays — do not appear here; \
         the annotated config below documents them in place.\n\n\
         | Key | Default |\n\
         |---|---|\n",
    );
    for (key, value) in rendered_scalar_rows() {
        let _ = writeln!(body, "| `{key}` | {value} |");
    }

    body.push_str(
        "\n## What a 2.0 server does nothing with\n\n\
         A phux 2.0 server and its terminal UI load these and do nothing with them. \
         `phux config check`, `phux config set` and the server's log name those that \
         you set.\n\n\
         | Key | Instead |\n\
         |---|---|\n",
    );
    for unused in phux_config::unused::UNUSED {
        let _ = writeln!(body, "| `{}` | {} |", unused.key, unused.instead);
    }

    debug_assert!(
        !DEFAULT_CONFIG_TOML.contains("```"),
        "default.toml must not break out of the fenced block"
    );
    let _ = write!(
        body,
        "\n## The annotated default config\n\n\
         The base layer embedded in the binary \
         (the files under `crates/phux-config/src/default/`, joined in \
         order), verbatim. `phux config init` writes a fully-commented projection of it, and \
         `phux config show --default` prints it.\n\n\
         ```toml\n{DEFAULT_CONFIG_TOML}```\n"
    );

    Page {
        file: "config.md",
        title: "Config settings",
        summary: "Every `config.toml` section, the scalar defaults, and \
                  the annotated default config.",
        lede: "Every `config.toml` section and setting, with the shipped defaults.",
        body,
    }
}

#[cfg(test)]
mod tests;
