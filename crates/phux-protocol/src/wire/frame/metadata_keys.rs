//! Conventional L3 metadata keys and their value codecs.

/// Conventional L3 metadata key renaming a session: the
/// server intercepts a `SET_METADATA` of `current\0new` and applies the
/// registry rename.
pub const SESSION_NAME_KEY: &str = "phux.session.name/v1";

/// Encode a [`SESSION_NAME_KEY`] value: `current\0new`.
#[must_use]
pub fn encode_session_rename(current: &str, new_name: &str) -> Vec<u8> {
    let mut value = current.as_bytes().to_vec();
    value.push(0);
    value.extend_from_slice(new_name.as_bytes());
    value
}

/// Decode a [`SESSION_NAME_KEY`] value into `(current, new)`.
///
/// `None` for anything other than UTF-8 `current\0new` with both sides
/// non-empty and no extra NULs.
#[must_use]
pub fn decode_session_rename(value: &[u8]) -> Option<(&str, &str)> {
    let text = std::str::from_utf8(value).ok()?;
    let (current, new_name) = text.split_once('\0')?;
    if current.is_empty() || new_name.is_empty() || new_name.contains('\0') {
        return None;
    }
    Some((current, new_name))
}

/// Conventional L3 metadata key creating a named session without attaching.
///
/// ADR-0019 / ADR-0027. Value: UTF-8 JSON `{ "name", "command"?, "cwd"? }`
/// written under `Scope::Global`; the server seeds the session and pane as
/// `ATTACH { CreateIfMissing }` would and records the result.
pub const SESSION_CREATE_KEY: &str = "phux.session.create/v1";

/// Global key where the server publishes the latest [`SESSION_CREATE_KEY`]
/// result as JSON `{ "name", "terminal_id" }`, since `SET_METADATA` has no
/// reply frame.
pub const SESSION_CREATE_RESULT_KEY: &str = "phux.session.created/v1";

/// Prefix for one-shot session-create result keys: a client that sends a
/// `request_token` reads `"{prefix}{request_token}"`, consumed on first GET.
pub const SESSION_CREATE_RESULT_KEY_PREFIX: &str = "phux.session.created/v1/";

/// Global key setting a session's keep-empty mark.
///
/// Value `name\0true` or `name\0false`, applied and broadcast, not stored. Clearing
/// the mark on a windowless session removes it, and always needs `TERMINATE` on
/// the session. Gated on
/// [`ServerFeature::KeepEmptySessions`](crate::caps::ServerFeature::KeepEmptySessions).
pub const SESSION_KEEP_EMPTY_KEY: &str = "phux.session.keep_empty/v1";

/// Global key claiming (`true`) or releasing (`false`) the writer's view
/// size lock.
///
/// Applied to the writing attachment, not stored or broadcast. While a view
/// holds the lock, only its `RESIZE_TERMINAL` and viewport size the panes of
/// its session it subscribes to; other views see them letterboxed or
/// cropped. A claim puts back the sizes the view last set, the newest claim
/// wins, and the lock ends with the attachment, so a client re-claims after
/// each `ATTACHED`. An older server stores the value and ignores it.
pub const VIEW_SIZE_LOCK_KEY: &str = "phux.view.size-lock/v1";

/// Global key grouping sessions under a project tag.
///
/// Stored, not intercepted (`docs/organization.md`). Value: `name\0project`,
/// both non-empty UTF-8. A `GET` returns the stored bytes. `DELETE` clears
/// the tag. Pickers group sessions that share the project side.
pub const SESSION_PROJECT_KEY: &str = "phux.session.project/v1";

/// Global key for the host a session is organized on.
///
/// Stored, not intercepted (`docs/organization.md`). Value: `name\0host`,
/// both non-empty UTF-8. A `GET` returns the stored bytes. `DELETE` clears
/// the tag. A focused satellite pane names its own host at save time; this
/// tag is the host recorded for a pane on the attached server.
pub const SESSION_HOST_KEY: &str = "phux.session.host/v1";

/// Global key for the directory a session is organized in.
///
/// Stored, not intercepted (`docs/organization.md`). Value: `name\0directory`,
/// both non-empty UTF-8. A `GET` returns the stored bytes. `DELETE` clears
/// the tag. Workspace save uses this tag when it is set, so a directory the
/// child could not enter still round-trips. The pane's own cwd stays the
/// directory the process actually started in.
pub const SESSION_DIRECTORY_KEY: &str = "phux.session.directory/v1";

// Keep the key-specific names for clients using the original API.
pub use decode_session_tag as decode_session_directory;
pub use decode_session_tag as decode_session_host;
pub use decode_session_tag as decode_session_project;
pub use encode_session_tag as encode_session_directory;
pub use encode_session_tag as encode_session_host;
pub use encode_session_tag as encode_session_project;

/// Encode a project, host or directory tag as `name\0value`.
#[must_use]
pub fn encode_session_tag(name: &str, value: &str) -> Vec<u8> {
    let mut bytes = name.as_bytes().to_vec();
    bytes.push(0);
    bytes.extend_from_slice(value.as_bytes());
    bytes
}

/// Decode a session tag into `(name, value)`, rejecting empty sides,
/// invalid UTF-8 and extra NULs.
#[must_use]
pub fn decode_session_tag(value: &[u8]) -> Option<(&str, &str)> {
    let text = std::str::from_utf8(value).ok()?;
    let (name, rest) = text.split_once('\0')?;
    if name.is_empty() || rest.is_empty() || rest.contains('\0') {
        return None;
    }
    Some((name, rest))
}

/// Encode a [`SESSION_KEEP_EMPTY_KEY`] value: `name\0true` or `name\0false`.
#[must_use]
pub fn encode_session_keep_empty(name: &str, keep: bool) -> Vec<u8> {
    format!("{name}\0{keep}").into_bytes()
}

/// Decode a [`SESSION_KEEP_EMPTY_KEY`] value into the session name and the
/// mark. `None` for anything other than UTF-8 `name\0true` or `name\0false`.
#[must_use]
pub fn decode_session_keep_empty(value: &[u8]) -> Option<(&str, bool)> {
    let (name, flag) = std::str::from_utf8(value).ok()?.split_once('\0')?;
    match flag {
        "true" => Some((name, true)),
        "false" => Some((name, false)),
        _ => None,
    }
}

/// Terminal-scoped key holding the public native-agent launch recipe (a
/// serialized `SpawnNativeAgent`) that `relaunch` replays. Stored opaquely.
pub const RESOURCE_NATIVE_LAUNCH_KEY: &str = "phux.native-launch/v1";

/// Terminal-scoped key holding freeform tags as a JSON array of unique,
/// non-empty strings (`docs/scripting.md#organizing-panes`). Stored opaquely.
pub const RESOURCE_TAGS_KEY: &str = "phux.tags/v1";

/// Terminal-scoped key holding outgoing link edges as a JSON array of
/// `{ "target": u32, "kind": str }`; `kind` is an open enum.
/// Stored opaquely.
pub const RESOURCE_LINK_KEY: &str = "phux.link/v1";

/// Terminal-scoped key naming the pane this one was started from, so a list
/// can fold children under their parent (`docs/scripting.md#child-panes`).
///
/// UTF-8 bare digits, the parent's local pane id (`7` for `@7`). Unlike a
/// spawn `parent`, it binds no lifecycle: closing the parent leaves the child,
/// which keeps naming it. The server refuses any other value or a pane naming
/// itself, and keeps it on the pane's record, so it survives upgrades and
/// restarts.
pub const RESOURCE_PARENT_KEY: &str = "phux.parent/v1";

/// Decode a [`RESOURCE_PARENT_KEY`] value: the parent's local pane id, never
/// the reserved 0.
#[must_use]
pub fn decode_pane_parent(value: &[u8]) -> Option<u32> {
    let text = std::str::from_utf8(value).ok()?;
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().filter(|id| *id != 0)
}

/// Terminal-scoped key holding the latest note posted with `phux notify`.
///
/// UTF-8 JSON `{ "level", "title", "body"?, "at", "id"? }`, `level` one of
/// `info`, `warn`, `error` (`docs/scripting.md#notes`). Each note replaces the
/// last. The server rate-limits it per pane.
pub const RESOURCE_NOTE_KEY: &str = "phux.note/v1";

/// Terminal-scoped key holding the pane's notify mode ([`PaneNotify`]).
///
/// UTF-8 `on`, `unread-only`, or `off` (`docs/status-bar.md#muting-a-pane`);
/// absent is `on`. The server refuses any other value and keeps the mode on
/// the pane's record, so it survives upgrades and restarts.
pub const RESOURCE_NOTIFY_KEY: &str = "phux.notify/v1";

/// A pane's [`RESOURCE_NOTIFY_KEY`] mode.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum PaneNotify {
    /// Notifications as configured.
    #[default]
    On,
    /// State, badges and counts only: no toast, sound or system notification.
    UnreadOnly,
    /// As `UnreadOnly`, and left out of counts such as the Dock's.
    Off,
}

impl PaneNotify {
    /// The stored word.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::UnreadOnly => "unread-only",
            Self::Off => "off",
        }
    }

    /// The mode a stored value names; `None` for anything else.
    #[must_use]
    pub fn decode(value: &[u8]) -> Option<Self> {
        [Self::On, Self::UnreadOnly, Self::Off]
            .into_iter()
            .find(|mode| mode.as_str().as_bytes() == value)
    }

    /// Whether the pane may raise a toast, sound or system notification.
    #[must_use]
    pub const fn alerts(self) -> bool {
        matches!(self, Self::On)
    }
}

/// Terminal-scoped key holding the declared agent identity and lifecycle.
///
/// `docs/program-sequences.md#the-agent-record`, ADR-0040. A consumer that finds it MUST
/// prefer it over title or screen heuristics. Stored opaquely.
pub const RESOURCE_AGENT_KEY: &str = "phux.agent/v1";

/// Maximum UTF-8 payload size accepted for a declared agent record.
pub const MAX_AGENT_RECORD_BYTES: usize = 4 * 1024;

/// Server-owned projection of a pending `AgentEvent::Asked`.
///
/// Value is the single byte `1` while any ask source still holds, and the
/// key is absent once none does. There is no wire event for a question
/// going away, so this tombstone is how a consumer learns the clear. A hub
/// copies the key read-only onto `Satellite` scopes; clients must not set
/// or delete it.
pub const RESOURCE_ASKED_KEY: &str = "phux.agent.asked/v1";

/// Conventional Terminal-scoped provenance for provider-native session resume.
///
/// Value: bounded UTF-8 JSON `{plugin_id, integration_id, native_id}` owned by
/// ADR-0068. `SPAWN_RESOURCE.agent_session` may install these opaque bytes
/// atomically with a local spawn; ordinary L3 reads and writes use this key.
pub const RESOURCE_AGENT_SESSION_KEY: &str = "phux.agent-session/v1";

/// Conventional Terminal-scoped metadata key for the server-observed
/// foreground process and available-shell answer.
///
/// It also carries the `icon` a program in the pane set
/// (`OSC 1337 ; SetUserVar=phux_icon`). Clients may read and subscribe to
/// this key but MUST NOT set or delete it.
pub const RESOURCE_PANE_OCCUPANT_KEY: &str = "phux.pane-occupant/v1";

/// Server-owned Terminal-scoped record of the connection that last typed
/// (a key or a paste) into the Terminal (`docs/building.md#who-is-typing`).
///
/// Value: UTF-8 JSON `{ "client", "client_name", "route", "remote" }` plus
/// `"platform"` when the sender reported one, rewritten only when the typing
/// connection changes and deleted when that connection closes. `client_name`
/// and `platform` are the sender's own `HELLO` words and `route` the whoami
/// `auth_route` word, so the record is a hint and never an authentication
/// fact. `client_name` stays free-form. phux's own programs send
/// `phux-tui/<version>`, `phux-cli/<version>`, or `phux-mcp/<version>`;
/// split on the last `/`, the same parse as the older `phux-client/<version>`.
/// Clients must not set or delete it.
pub const RESOURCE_CONTROLLER_KEY: &str = "phux.controller/v1";

/// Server-owned Terminal-scoped record of the view whose size the Terminal
/// has: the connection whose `RESIZE_TERMINAL` or viewport last set it
/// (`docs/building.md#who-sized-a-pane`).
///
/// Value: UTF-8 JSON `{ "client", "client_name" }` plus `"platform"` when the
/// sizer reported one, the same words as [`RESOURCE_CONTROLLER_KEY`].
/// Rewritten only when the sizing view changes and deleted when its
/// connection closes. A view letterboxing the pane reads it to say who made
/// it smaller. Clients must not set or delete it.
pub const RESOURCE_SIZED_BY_KEY: &str = "phux.sized-by/v1";

/// Server-owned Terminal-scoped record of the TCP ports the pane's process
/// tree listens on (`docs/building.md#which-ports-a-pane-listens-on`).
///
/// Value: UTF-8 JSON `{ "ports": [{ "port", "address", "family", "pid" }] }`,
/// one entry per bound `(family, address, port)`, sorted by port and capped
/// at 64. Sampled with the pane's foreground process (at most every few
/// seconds), rewritten only when the list changes, and `[]` once the pane's
/// process exits. Absent until the first sample, on a platform the server
/// cannot ask, and once the pane's processes stop being readable. Clients
/// must not set or delete it.
pub const RESOURCE_PORTS_KEY: &str = "phux.ports/v1";

/// Server-owned Terminal-scoped record of the pane's last five notes,
/// oldest first, one per `id`: UTF-8 JSON `{ "notes": [...] }`.
pub const RESOURCE_NOTE_HISTORY_KEY: &str = "phux.note-history/v1";

/// Server-owned global index of OSC 7577 program-resume records.
///
/// JSON object keyed by the resource key's text form. Each value is
/// `{ "command", "trusted", "tried" }` with `command` already escaped.
/// The per-pane token is never included. Clients may read it and must not write it.
pub const PROGRAM_RESUME_INDEX_KEY: &str = "phux.program-resume/v1";

/// Server-computed global plan of what `phux restore` would do, answered
/// on read and never stored.
///
/// JSON object keyed by the resource key's text form, one entry per
/// Terminal a relaunch could start now: `{ "action": TEXT }` (`"shell"`,
/// `"resume INTEGRATION session ID"`, `"run: COMMAND"`, ...) or
/// `{ "refused": REASON }`, the reason the relaunch would be refused.
/// Clients may read it and must not write it.
pub const RESTORE_PLAN_KEY: &str = "phux.restore-plan/v1";

/// Read-only global projection of cold-start admission, including live panes.
/// Unlike the restore preview it never contains argv, paths or session tokens.
pub const REBOOT_PLAN_KEY: &str = "phux.reboot-plan/v1";

/// The server's effective recovery policy and snapshot of its Terminal recipes.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct RebootPlan {
    /// Whether the running restore policy still matches the next startup's.
    pub policy_current: bool,
    /// Whether the server automatically starts panes.
    pub on_start: bool,
    /// Whether the server accepts OSC 7577.
    pub program_resume: bool,
    /// Configured limit, not a guarantee that output was saved.
    pub scrollback: u32,
    /// Keyed by full resource key, never a transient pane id.
    pub panes: std::collections::BTreeMap<String, RebootEntry>,
}

/// A prediction is only valid for the resource revision it was made for.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct RebootEntry {
    /// Organization resource revision.
    pub revision: u64,
    /// Result of applying the current relaunch policy.
    pub action: RebootAction,
    /// Only for a live OSC 7577 owner whose start time still matches.
    pub owner_pid: Option<i32>,
}

/// What a terminal recipe can bring back, not what is currently running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RebootAction {
    /// The pane's shell only.
    Shell,
    /// A native integration with a conversation identity.
    Agent,
    /// A fresh integration, without a conversation identity.
    Fresh,
    /// A trusted OSC 7577 command.
    Program,
    /// A configured OSC 7501 recipe.
    Legacy,
    /// A command not admitted by the current policy.
    Refused,
    /// The recipe's directory is no longer available.
    MissingDirectory,
    /// A required executable is not available to the server.
    MissingExecutable,
}

/// Server-owned OSC 7501 record index and active status.
pub const RESOURCE_PROGRAM_STATUS_KEY: &str = "phux.program-status/v1";

/// Server-owned OSC 7501 records; the empty suffix addresses the root.
pub const RESOURCE_PROGRAM_STATUS_RECORD_PREFIX: &str = "phux.program-status.record/v1/";

/// Maximum encoded `phux.agent-session/v1` record accepted by server mutations.
pub const MAX_AGENT_SESSION_RECORD_BYTES: usize = 4 * 1024;

/// Global config-reload doorbell.
///
/// The value is a fresh nonce (so SET dedup
/// does not swallow it); subscribers re-read their own local config on each
/// non-tombstone change and MUST keep the previous config if the re-read
/// fails. Config never crosses the wire. A server with
/// `features_ext2.CONFIG_RELOAD_OUTCOME` re-reads its own config first and
/// stores a JSON [`ConfigReloadOutcome`] instead of the nonce.
pub const CONFIG_RELOAD_KEY: &str = "phux.config.reload/v1";

/// What a server with `features_ext2.CONFIG_RELOAD_OUTCOME` stores under
/// [`CONFIG_RELOAD_KEY`] after it handled the doorbell.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ConfigReloadOutcome {
    /// The nonce the writer set, lossily decoded, so a writer can tell its
    /// own reload from a later one.
    pub nonce: String,
    /// Why the server kept its running config, absent when it applied the
    /// re-read one. Attached clients judge their own config separately.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
    /// The top-level config sections that differ from the config the server
    /// last applied, sorted; empty when none did. Absent when refused, and
    /// from a server that cannot say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed: Option<Vec<String>>,
    /// Each `[[mirrors]]` or `[[producers]]` entry that does not run as it
    /// says after this reload: `SESSION: reason`. Absent when all do, and from
    /// a server that does not check.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_applied: Vec<String>,
}

/// `Global`-scope key family of the server-owned approval records.
///
/// `phux.approval/v1/<id>` holds one held action's JSON description
/// (`docs/agents.md#safety`) while it awaits a decision, and is deleted when
/// the action is decided, expires, or is withdrawn. No client may set or
/// delete a key in this family.
pub const APPROVAL_KEY_PREFIX: &str = "phux.approval/v1/";

/// `Global`-scope key family a decision is written to.
///
/// `SET_METADATA { Global, "phux.approval.decide/v1/<id>" }` with value
/// `approve` or `deny`. The server intercepts the write, classifies it as
/// `SIGNAL` on the held action's subject, and stores nothing.
pub const APPROVAL_DECIDE_KEY_PREFIX: &str = "phux.approval.decide/v1/";

/// `Global`-scope key family a device registers a background-push grant
/// under (`docs/protocol-files.md#background-push`).
///
/// `phux.push/v1/<device>` holds a client-owned UTF-8 JSON object naming the
/// gateway the device trusts, the bearer secret that gateway minted for it,
/// and the id the device knows this server by. The server posts a
/// content-free notice there when an agent asks while the connection that
/// wrote the key is gone, and, when the object says `"finished": true`, when
/// an agent finishes.
pub const PUSH_GRANT_KEY_PREFIX: &str = "phux.push/v1/";

/// `Global`-scope key family a device registers its Lock Screen card under
/// (`docs/protocol-files.md#live-activity`).
///
/// `phux.live/v1/<device>` holds the same object as a push grant, its
/// `gateway` the device's Live Activity endpoint. While the connection that
/// wrote the key is gone, the server posts how many agents wait and work
/// there whenever either count moves.
pub const LIVE_GRANT_KEY_PREFIX: &str = "phux.live/v1/";

/// A decision's value: release the held action once.
pub const APPROVAL_APPROVE: &[u8] = b"approve";

/// A decision's value: refuse the held action.
pub const APPROVAL_DENY: &[u8] = b"deny";

/// Whether `value` is a decision a decide key accepts.
#[must_use]
pub fn is_approval_decision(value: &[u8]) -> bool {
    value == APPROVAL_APPROVE || value == APPROVAL_DENY
}
