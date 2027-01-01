//! What the server is started with.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use phux_config::loader;
use phux_resource::creator::Creator;
use phux_terminal_api::TerminalEngineFactory;
use tokio_util::sync::CancellationToken;

use super::{Again, Interpreter, JUDGES_WITHIN, Listen, Programs, Settings, Start};
use crate::audit::AuditReads;
use crate::hub::SatelliteSource;
use crate::plugin_startup::{PluginStartupConfig, config_from};
use crate::runtime::ServerEnv;
use crate::uplink::UplinkSource;

/// What the server is started with.
#[derive(Debug)]
pub struct Config {
    /// Its own directory, for the store and the socket. Made when it is not
    /// there.
    pub dir: PathBuf,
    /// What the host is called.
    pub name: String,
    /// What draws terminals.
    pub engine: Arc<dyn TerminalEngineFactory>,
    /// What the person's config says.
    pub settings: Settings,
    /// More creators that are built into it, beside those of terminals and of
    /// agents' sessions.
    pub creators: Vec<Arc<dyn Creator>>,
    /// Those that this program is when it is started for them.
    pub programs: Programs,
    /// What speaks another protocol for it.
    pub interpreter: Option<Interpreter>,
    /// How long a creator gets to judge an answer before its sender hears
    /// that nobody knows.
    pub judges_within: Duration,
    /// Reads which computers are linked, each time one is asked for.
    pub linked: SatelliteSource,
    /// Reads which computers this one connects to for them to reach it.
    pub uplinks: Option<UplinkSource>,
    /// Where the mail and claims go of computers that joined this one. Without
    /// it they are refused.
    pub work_store: Option<phux_work::Client>,
    /// The program that reaches those behind ssh.
    pub ssh: OsString,
    /// What runs beside it: scripts of plugins, and commands on an event.
    pub plugins: Option<PluginStartupConfig>,
    /// Where others can come in.
    pub listen: Listen,
    /// Ends the server.
    pub stop: CancellationToken,
    /// How the program that takes its place is started. Without it, nothing
    /// does.
    pub again: Option<Again>,
    /// What it does that another does not.
    pub start: Start,
    /// How the audit log keeps what the owner only reads.
    pub audit_reads: AuditReads,
}

impl Config {
    /// A server in `dir` that does what the person's config says, alone.
    #[must_use]
    pub fn of(
        theirs: &phux_config::Config,
        dir: PathBuf,
        engine: Arc<dyn TerminalEngineFactory>,
    ) -> Self {
        let mut plugins = config_from(&loader::config_path(), &theirs.plugins, &dir);
        plugins.profile = phux_config::instance::state_dir();
        Self {
            dir,
            name: phux_config::instance::local_host_name(),
            engine,
            settings: Settings::of(theirs),
            creators: Vec::new(),
            programs: Programs::new(),
            interpreter: None,
            judges_within: JUDGES_WITHIN,
            linked: SatelliteSource::new(|| {
                let config = loader::load().map_err(|why| why.to_string())?;
                Ok(config.satellites)
            }),
            uplinks: None,
            work_store: None,
            ssh: ServerEnv::from_process().ssh_program(),
            plugins: Some(plugins),
            listen: Listen::default(),
            stop: CancellationToken::new(),
            again: None,
            start: Start::default(),
            audit_reads: theirs.audit.reads,
        }
    }
}
