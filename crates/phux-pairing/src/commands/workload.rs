//! `phux workload` — the mTLS workload authority (ADR-0116,
//! `docs/remote.md#who-can-connect`).
//!
//! Its verbs: `authority [--init|--rotate]`, `add-key`
//! (enroll a certificate or sign a CSR, read from stdin or `--file`, never argv),
//! `list`, `repair-paired`, `grant`/`ungrant` (one scope, no re-pair), `renew` (a
//! new key for the same credential), `revoke`, and `sync-managed` (an
//! organization's credentials, as one document).
//!
//! Like `phux pair` these write the state directory directly; a running server
//! sees the new registry generation on its next connection. Nothing here reads or
//! prints a private key, the CA key's path, or any user-supplied path (a
//! mis-pasted value could be key material).

use std::path::PathBuf;
use std::process::ExitCode;

use jiff::Timestamp;
use phux_edge::workload::{self, MaterialError, WorkloadError, WorkloadPaths};
use usage::{Subcommands, ValueEnum};

use super::duration::{DAY_MS, DurationArg, Secs};
use super::json_err::{self, CliError, codes};

mod add_key;
mod registry;
mod renew;

use self::add_key::{AddKey, IssuedTo, add_key};
use self::registry::{authority, change_scope, list, repair_paired, revoke, rotate, sync_managed};

/// Who an enrolled credential is for: `--principal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum Principal {
    /// A device a person uses: its takeover of a terminal's input beats an
    /// agent's, and no agent can take input from it.
    Human,
    /// An unattended workload: a non-human principal.
    Automation,
}

impl From<Principal> for workload::EnrolledFor {
    fn from(principal: Principal) -> Self {
        match principal {
            Principal::Human => Self::Human,
            Principal::Automation => Self::Automation,
        }
    }
}

#[derive(Debug, Subcommands)]
pub(crate) enum WorkloadAction {
    /// Print the workload CA fingerprint
    ///
    /// Prints only the `sha256:` fingerprint clients pin. `--init` creates
    /// the CA first when none exists; an existing CA is never replaced.
    /// `--rotate` replaces it with a new CA and re-issues the server
    /// certificate under it: every client then refuses this server, naming
    /// both fingerprints, until it re-pairs.
    Authority {
        /// Create the CA if it does not exist yet.
        #[usage(long, conflicts("--rotate"))]
        init: bool,

        /// Replace the CA with a new one and re-issue the server
        /// certificate under it. Every client must re-pair, and
        /// every workload credential re-enroll; the replaced files are kept
        /// beside the new ones as `*.retired-<unix>`. Restart the server to
        /// present it.
        #[usage(long)]
        rotate: bool,
    },
    /// Enroll a client certificate, or sign a CSR into one
    ///
    /// Reads one PEM client certificate issued by this authority, or one PEM
    /// certificate signing request, from stdin or from `--file`. Key material
    /// is never taken from the command line, and input that contains a
    /// private key is refused. A CSR is signed into a client certificate
    /// written to the new file `--cert-out` names, or printed with
    /// `--cert-stdout`.
    AddKey {
        /// Read the certificate or CSR from this file instead of stdin.
        #[usage(long, value_name = "PATH")]
        file: Option<PathBuf>,

        /// Scope ceiling as `<verb>[,<verb>...]@<selector>`, where a verb is
        /// inventory, observe, create, bind, input, signal, organize,
        /// terminate, or `*`, and a selector is global, host, host:NAME,
        /// session:KEY, or resource:KEY (a record's full 26-character key,
        /// the `key` of a `phux ls --json` row; a session or pane number
        /// is not a lasting name, so `group:ID` and `terminal:ID` are
        /// refused), or a control class: `page`, `window`, `display`, alone
        /// or as CLASS:HOST, the only selectors besides resource:KEY that
        /// let input reach a mirrored page, window or display, or let
        /// observe watch a mirrored window or display. A human device
        /// enrolled with the full-control pairing ceiling also gets
        /// `observe@display` and `observe@window`. Repeatable; at least one
        /// is required.
        #[usage(long, value_name = "VERBS@SELECTOR")]
        scope: Vec<String>,

        /// How long until the credential expires, from 1m to 20 years
        /// (7300d). A bare number is seconds.
        #[usage(long, default = "90d", value_name = "DURATION")]
        expires_in: DurationArg<Secs, 60_000, { 7_300 * DAY_MS }>,

        /// New file to write the certificate issued for a CSR to. A CSR
        /// needs this or `--cert-stdout`; never overwrites an existing file.
        #[usage(long, value_name = "PATH", conflicts("--cert-stdout"))]
        cert_out: Option<PathBuf>,

        /// Print the certificate chain issued for a CSR (leaf, then the CA)
        /// on stdout instead of writing a file: as PEM, or as the
        /// `certificate_chain` field of the `--json` document. This is how
        /// `phux host add` enrolls over ssh; the chain is public.
        #[usage(long)]
        cert_stdout: bool,

        /// Revoke this credential (`sha256:...`) in the same registry write
        /// that enrolls the new one, so a re-enrolled client never holds two
        /// live credentials. One the registry does not hold is ignored.
        #[usage(long, value_name = "CREDENTIAL_ID")]
        replace: Option<String>,

        /// Who the credential is for: `human` (a device a person uses) or
        /// `automation`. Decides input-lease precedence, never scope.
        /// Omitted, the legacy six-verb pairing ceiling infers a person's
        /// device; other ceilings infer automation. Pairing records `human`
        /// explicitly. This flag never adds permissions.
        #[usage(long, value_enum)]
        principal: Option<Principal>,
    },
    /// List enrolled credentials
    List {
        /// Also print each credential's public key (hex DER).
        #[usage(long)]
        public_keys: bool,
    },
    /// Restore full control to a device enrolled with the old pairing ceiling
    ///
    /// Adds organize and terminate only to the named active human device
    /// whose ceiling is exactly the legacy full-control pairing grant.
    /// Custom scopes, automation, expired and revoked credentials are refused.
    /// Keeps its key and expiry; no re-pair or server restart is needed.
    /// Reconnect the device afterwards to use the new permissions. Repeating
    /// this for an already repaired device changes nothing.
    RepairPaired {
        /// The device's `sha256:...` id from `phux workload list`.
        #[usage(value_name = "CREDENTIAL_ID")]
        credential_id: String,
    },
    /// Add one scope grant to an enrolled credential, without re-pairing
    ///
    /// The scope is `<verb>[,<verb>...]@<selector>`, as `add-key --scope`
    /// takes it, plus the control selectors `page`, `window`, `display`
    /// and `page:HOST`, `window:HOST`, `display:HOST`: `input@display` lets
    /// the device type and click on this machine's mirrored screens, and
    /// `observe@display` lets it watch them, which no terminal grant does.
    /// Prints what the grant lets the device do. The device gets it at its
    /// next connection.
    Grant {
        /// The credential's `sha256:...` id from `phux workload list`.
        #[usage(value_name = "CREDENTIAL_ID")]
        credential_id: String,
        /// The grant, e.g. `observe@display` or `input@window:powerhouse-1`.
        #[usage(value_name = "VERBS@SELECTOR")]
        scope: String,
    },
    /// Remove one scope grant from an enrolled credential
    ///
    /// Removes every scope equal to the one given. A running server ends
    /// the device's live connections that relied on it; the device
    /// reconnects with what remains. The last scope cannot be removed:
    /// revoke the credential instead.
    Ungrant {
        /// The credential's `sha256:...` id from `phux workload list`.
        #[usage(value_name = "CREDENTIAL_ID")]
        credential_id: String,
        /// The grant to remove, as `phux workload list` prints it.
        #[usage(value_name = "VERBS@SELECTOR")]
        scope: String,
    },
    /// Give a credential a new key, with the rights it has
    ///
    /// Reads PEM from stdin, in two steps, with the certificate that is
    /// replaced at the end both times. A certificate signing request is
    /// signed and the certificate printed; nothing changes yet. That
    /// certificate then puts its key in the place of the old one: scopes, name
    /// and kind stay, it lasts as long as the old one was made for, the old
    /// key's connections end, and `list` and `revoke` know one credential, by
    /// the new key's id. This is how `phux host renew` works over
    /// ssh. A revoked credential is not renewed, nor one that came by a link
    /// of `phux pair --only`: that takes a new link.
    Renew {
        /// The credential's `sha256:...` id from `phux workload list`.
        #[usage(value_name = "CREDENTIAL_ID")]
        credential_id: String,
    },
    /// Revoke a credential: new connections are refused and live ones end
    ///
    /// A running server observes the registry write and closes every
    /// connection the credential admitted; no restart is needed. `phux pair
    /// revoke` accepts the same `sha256:` ids. A linked machine's credential
    /// ends its link to this hub. A `t-...` ticket id withdraws an enrollment code
    /// nobody has used yet.
    Revoke {
        /// Credential id (`sha256:...`) printed by `add-key` or `list`, or
        /// an unspent enrollment ticket (`t-...`) printed by `phux pair
        /// --enroll` or `phux host ticket`.
        #[usage(value_name = "CREDENTIAL_ID")]
        credential_id: String,
    },
    /// Replace an organization's managed credentials with one document
    ///
    /// Reads `{"v":1,"org":NAME,"roots":[PEM CA...],"credentials":[...]}`
    /// from FILE, or stdin when FILE is `-` or omitted. Each credential is a
    /// PEM `certificate` that chains to one of `roots`, `scopes` as `add-key
    /// --scope` takes them, a `principal` (`human` or `automation`), and an
    /// optional `subject` and RFC 3339 `expires_at` (clamped to the
    /// certificate's expiry). Every credential this organization managed
    /// before is replaced; others are untouched. A removed credential's live
    /// connections end. A managed credential connects without a pairing
    /// token, so only feed this a document from a control plane you trust.
    SyncManaged {
        /// The organization: 1 to 63 of a-z, 0-9, and `-`; must match the
        /// document's `org`.
        #[usage(long, value_name = "NAME")]
        org: String,
        /// The document, or `-` for stdin (the default).
        #[usage(value_name = "FILE")]
        file: Option<PathBuf>,
    },
}

/// `phux workload ...`. Exit 0 on success, 1 on any refusal or failure.
pub(crate) fn run_action(action: WorkloadAction, json: bool) -> ExitCode {
    match done(action) {
        Ok(report) => report.print(json),
        Err(error) => json_err::emit(json, &error, 1),
    }
}

/// Do it, and give what there is to say.
pub(crate) fn done(action: WorkloadAction) -> Result<Report, CliError> {
    let paths = WorkloadPaths::from_env();
    match action {
        WorkloadAction::Authority {
            init: _,
            rotate: true,
        } => rotate(&paths),
        WorkloadAction::Authority {
            init,
            rotate: false,
        } => authority(&paths, init),
        WorkloadAction::AddKey {
            file,
            scope,
            expires_in,
            cert_out,
            cert_stdout,
            replace,
            principal,
        } => add_key(
            &paths,
            &AddKey {
                file,
                scopes: scope,
                expires_in: expires_in.secs_i64(),
                issued: match cert_out {
                    Some(path) => IssuedTo::File(path),
                    None if cert_stdout => IssuedTo::Stdout,
                    None => IssuedTo::Nowhere,
                },
                replace,
                principal: principal.map(workload::EnrolledFor::from),
            },
        ),
        WorkloadAction::List { public_keys } => list(&paths, public_keys),
        WorkloadAction::RepairPaired { credential_id } => repair_paired(&paths, &credential_id),
        WorkloadAction::Grant {
            credential_id,
            scope,
        } => change_scope(&paths, &credential_id, &scope, true),
        WorkloadAction::Ungrant {
            credential_id,
            scope,
        } => change_scope(&paths, &credential_id, &scope, false),
        WorkloadAction::Renew { credential_id } => renew::renew(&paths, &credential_id),
        WorkloadAction::Revoke { credential_id } => revoke(&paths, &credential_id),
        WorkloadAction::SyncManaged { org, file } => sync_managed(&paths, &org, file.as_deref()),
    }
}

/// A successful action's output: one JSON document, or prose lines. With
/// `payload` (an issued chain for `--cert-stdout`), the prose goes to stderr
/// so stdout carries the PEM alone.
pub(crate) struct Report {
    pub(crate) document: serde_json::Value,
    pub(crate) prose: Vec<String>,
    pub(crate) payload: Option<String>,
}

impl Report {
    pub(crate) fn print(&self, json: bool) -> ExitCode {
        if json {
            return crate::output::json(&self.document);
        }
        match &self.payload {
            Some(payload) => {
                for line in &self.prose {
                    info!("{line}");
                }
                out!("{payload}");
            }
            None => {
                for line in &self.prose {
                    outln!("{line}");
                }
            }
        }
        ExitCode::SUCCESS
    }
}

/// Map a workload failure to the CLI error vocabulary, with the way out.
pub(crate) fn cli_error(error: &WorkloadError) -> CliError {
    let remedy = match error {
        WorkloadError::AuthorityMissing => "run `phux workload authority --init` first",
        WorkloadError::NotIssuedByAuthority => {
            "enroll a CSR instead, and this authority issues the certificate"
        }
        WorkloadError::Material(MaterialError::PrivateKey) => {
            "generate a CSR beside the key (`openssl req -new -key KEY -subj /CN=workload`) and pipe that"
        }
        WorkloadError::InvalidScope { .. } | WorkloadError::NoScopes => {
            "pass --scope VERBS@SELECTOR, for example --scope observe,input@host"
        }
        WorkloadError::InvalidShareGrant => {
            "a share grant is read@share:NAME or rw@share:NAME/prefix"
        }
        WorkloadError::InvalidShareExpiry => "a share grant expires within 12 hours",
        WorkloadError::UnstableSelector { .. } => {
            "name a session or Terminal by its record key (session:<key> or resource:<key>, the `key` `phux ls --json` prints); a session or pane number is not a lasting name"
        }
        WorkloadError::NotFound(id) if workload::is_canonical_credential_id(id) => {
            "a renewed key has another id; `phux workload list` lists who gets in"
        }
        WorkloadError::CannotRenew(_) => {
            "`phux host add` over ssh, or a new link, adds the computer anew"
        }
        WorkloadError::Insecure { .. } | WorkloadError::PartialPair { .. } => {
            "workload authority files are owner-only regular files in a directory only their owner can write"
        }
        _ => "",
    };
    CliError::new(codes::WORKLOAD, error.to_string(), remedy)
}

pub(crate) fn timestamp(seconds: i64) -> String {
    Timestamp::from_second(seconds)
        .ok()
        .map_or_else(|| seconds.to_string(), |at: Timestamp| format!("{at:.0}"))
}

/// Run `phux workload` as parsed.
pub fn run(args: crate::commands::WorkloadArgs) -> ExitCode {
    run_action(args.action, args.json)
}
