//! The `Command` enum every verb is declared in, one `Args` struct per
//! verb in the modules below, grouped by the help heading they list under.

mod agents;
mod attach;
mod clipboard;
#[cfg(feature = "line2")]
mod creator;
mod credentials;
mod fleet;
mod git;
mod machines;
mod maintain;
mod more;
mod open_url;
mod options;
mod pane;
mod pane_input;
mod pane_read;
mod panes;
mod process;
mod project;
mod recording;
mod reopen;
mod server;
mod sessions;
mod settings;
mod slot;
mod terminfo;

pub(crate) use self::agents::*;
pub(crate) use self::attach::*;
pub(crate) use self::clipboard::*;
#[cfg(feature = "line2")]
pub(crate) use self::creator::*;
pub(crate) use self::credentials::*;
pub(crate) use self::fleet::*;
pub(crate) use self::git::*;
pub(crate) use self::machines::*;
pub(crate) use self::maintain::*;
pub(crate) use self::more::*;
pub(crate) use self::open_url::*;
pub(crate) use self::options::*;
pub(crate) use self::pane::*;
pub(crate) use self::pane_input::*;
pub(crate) use self::pane_read::*;
pub(crate) use self::panes::*;
pub(crate) use self::process::*;
pub(crate) use self::project::*;
pub(crate) use self::recording::*;
pub(crate) use self::reopen::*;
pub(crate) use self::server::*;
pub(crate) use self::sessions::*;
pub(crate) use self::settings::*;
pub(crate) use self::slot::*;
pub(crate) use self::terminfo::*;

use usage::Subcommands;

#[derive(Debug, Subcommands)]
pub(crate) enum Command {
    /// Run the bundled agent-stats plugin's native worker.
    #[usage(hide)]
    AgentStatsWorker {
        #[usage(long)]
        publish: bool,
    },

    #[usage(help_heading = "Scripting", display_order = 147)]
    RuntimeInfo(RuntimeInfoArgs),
    #[usage(alias = "a")]
    #[usage(help_heading = "Sessions", display_order = 10)]
    Attach(AttachArgs),

    #[usage(help_heading = "Tabs and panes", display_order = 50)]
    Native(super::native_terminal::NativeArgs),

    #[usage(help_heading = "Machines", display_order = 91)]
    Server(ServerArgs),

    #[usage(alias = "list")]
    #[usage(help_heading = "Sessions", display_order = 12)]
    Ls(LsArgs),

    #[usage(help_heading = "Scripting", display_order = 148)]
    Whoami(WhoamiArgs),

    #[usage(help_heading = "Maintain", display_order = 117)]
    Version(VersionArgs),

    #[usage(help_heading = "Maintain", display_order = 110)]
    Status(StatusArgs),

    #[usage(help_heading = "Maintain", display_order = 126)]
    Perf(PerfArgs),

    #[usage(help_heading = "Sessions", display_order = 11)]
    New(NewArgs),

    #[usage(help_heading = "Tabs and panes", display_order = 30)]
    Spawn(SpawnArgs),

    #[usage(help_heading = "Agents", display_order = 61)]
    Launch(LaunchArgs),

    #[usage(help_heading = "Sessions", display_order = 13)]
    Kill(KillArgs),

    #[usage(name = "insert-pane")]
    #[usage(help_heading = "Tabs and panes", display_order = 44)]
    InsertPane(InsertPaneArgs),

    #[usage(help_heading = "Tabs and panes", display_order = 38)]
    Mv(MvArgs),

    #[usage(name = "swap-pane")]
    #[usage(help_heading = "Tabs and panes", display_order = 43)]
    SwapPane(SwapPaneArgs),

    #[usage(help_heading = "Tabs and panes", display_order = 45)]
    Slot(SlotArgs),

    #[usage(help_heading = "Tabs and panes", display_order = 37)]
    Resize(ResizeArgs),

    #[usage(name = "open-url")]
    #[usage(help_heading = "Tabs and panes", display_order = 49)]
    OpenUrl(OpenUrlArgs),

    #[usage(help_heading = "Tabs and panes", display_order = 51)]
    Clipboard(ClipboardArgs),

    #[usage(help_heading = "Tabs and panes", display_order = 53)]
    Pane(PaneArgs),

    #[usage(help_heading = "Sessions", display_order = 15)]
    Detach(DetachArgs),

    #[usage(help_heading = "Agents", display_order = 70)]
    Take(TakeArgs),

    #[usage(help_heading = "Agents", display_order = 71)]
    Give(GiveArgs),

    #[usage(help_heading = "Agents", display_order = 63)]
    Signal(SignalArgs),

    #[usage(help_heading = "Agents", display_order = 74)]
    Notify(NotifyArgs),

    #[usage(help_heading = "Agents", display_order = 75)]
    NotifyMode(NotifyModeArgs),

    #[usage(help_heading = "Agents", display_order = 76)]
    Seen(SeenArgs),

    #[usage(help_heading = "Agents", display_order = 64)]
    Mission(MissionArgs),

    #[cfg(feature = "decision-inbox")]
    #[usage(help_heading = "Agents", display_order = 64)]
    Decision(super::decision::Args),

    #[usage(help_heading = "Agents", display_order = 65)]
    Mail(MailArgs),

    #[usage(help_heading = "Agents", display_order = 73)]
    Chat(super::chat::ChatArgs),

    #[usage(help_heading = "Agents", display_order = 66)]
    Claim(ClaimArgs),

    #[usage(help_heading = "Agents", display_order = 67)]
    Approvals(ApprovalsArgs),

    #[usage(help_heading = "Agents", display_order = 79)]
    Credentials(CredentialsArgs),

    #[usage(help_heading = "Agents", display_order = 77)]
    Approve(ApproveArgs),

    #[usage(help_heading = "Agents", display_order = 78)]
    Deny(DenyArgs),

    #[usage(help_heading = "Maintain", display_order = 115)]
    Update(UpdateArgs),

    #[usage(help_heading = "Maintain", display_order = 120)]
    Channel(ChannelArgs),

    #[usage(help_heading = "Maintain", display_order = 116)]
    Upgrade(UpgradeArgs),

    #[usage(help_heading = "Sessions", display_order = 16)]
    Rename(RenameArgs),

    #[usage(help_heading = "Tabs and panes", display_order = 46)]
    Lock(LockArgs),

    #[usage(help_heading = "Tabs and panes", display_order = 47)]
    Unlock(UnlockArgs),

    #[usage(help_heading = "Sessions", display_order = 14)]
    Rm(RmArgs),

    #[usage(help_heading = "Sessions", display_order = 20)]
    Relaunch(RelaunchArgs),

    #[usage(help_heading = "Sessions", display_order = 17)]
    Restore(RestoreArgs),

    #[usage(help_heading = "Tabs and panes", display_order = 52)]
    Reopen(ReopenArgs),

    #[usage(help_heading = "Sessions", display_order = 21)]
    Organize(OrganizeArgs),

    #[usage(help_heading = "Tabs and panes", display_order = 31)]
    Snapshot(SnapshotArgs),

    #[usage(name = "send-keys")]
    #[usage(help_heading = "Tabs and panes", display_order = 32)]
    SendKeys(SendKeysArgs),

    #[usage(help_heading = "Tabs and panes", display_order = 40)]
    Upload(UploadArgs),

    #[usage(help_heading = "Machines", display_order = 97)]
    Download(DownloadArgs),

    #[usage(help_heading = "Machines", display_order = 94)]
    Cp(CpArgs),

    #[usage(help_heading = "Tabs and panes", display_order = 48)]
    Git(GitArgs),

    #[usage(help_heading = "Machines", display_order = 95)]
    Forward(ForwardArgs),

    #[usage(help_heading = "Machines", display_order = 98)]
    Share(super::share::ShareArgs),

    #[usage(alias = "send")]
    #[usage(help_heading = "Tabs and panes", display_order = 33)]
    Paste(PasteArgs),

    #[usage(help_heading = "Tabs and panes", display_order = 39)]
    Search(SearchArgs),

    #[usage(help_heading = "Tabs and panes", display_order = 35)]
    Wait(WaitArgs),

    #[usage(help_heading = "Tabs and panes", display_order = 36)]
    Watch(WatchArgs),

    #[usage(help_heading = "Tabs and panes", display_order = 42)]
    On(OnArgs),

    #[usage(help_heading = "Scripting", display_order = 144)]
    Process(ProcessArgs),

    #[usage(help_heading = "Scripting", display_order = 146)]
    Resource(ResourceArgs),

    #[usage(help_heading = "Scripting", display_order = 145)]
    Terminal(TerminalArgs),

    #[usage(help_heading = "Scripting", display_order = 140)]
    Api(ApiArgs),

    #[usage(help_heading = "Recording", display_order = 105)]
    Rec(RecArgs),

    /// Play a recording back as a live pane.
    #[usage(
        help = "Play a recording back as a live pane",
        long_help = "Play a recording back as a live pane\n\n\
            Creates a new pane fed from FILE, then prints its id. The \
            result is an ordinary pane: attach it, `phux snapshot` it, `phux resize` it, \
            watch it from an agent, or `phux kill` it. It is not a viewer for your own \
            shell — for that, `asciinema play FILE` is the right tool and needs no server.\n\n\
            TARGET says WHERE the pane goes: the playback pane is created beside it, \
            splitting its tab. TARGET is never written to, and no flag makes playback \
            take over a pane that already has a shell in it. The default is `.`, the \
            focused pane.\n\n\
            The pane is resized to the recording's own grid first, and to each resize the \
            recording contains, so lines wrap where they wrapped when it was captured; \
            --no-fit leaves the grid alone. When the recording ends the pane holds its \
            final frame until you kill it, so nothing races the last byte; --close ends \
            the pane instead.",
        example = "phux play demo.cast",
        example = "phux play --speed 2 demo.cast work:1.0",
        example = "phux play --loop --idle-limit 0.5 --json demo.cast"
    )]
    #[usage(help_heading = "Recording", display_order = 106)]
    Play(PlayArgs),

    #[usage(help_heading = "Agents", display_order = 62)]
    Ask(AskArgs),

    #[usage(help_heading = "Agents", display_order = 72)]
    Pick(PickArgs),

    #[usage(help_heading = "Agents", display_order = 60)]
    Agent(AgentArgs),

    #[usage(help_heading = "Tabs and panes", display_order = 34)]
    Run(RunArgs),

    #[usage(help_heading = "Maintain", display_order = 114)]
    Config(ConfigArgs),

    #[usage(help_heading = "Maintain", display_order = 123)]
    Migrate(MigrateArgs),

    #[usage(help_heading = "Maintain", display_order = 121)]
    Plugin(PluginArgs),

    #[usage(help_heading = "Maintain", display_order = 127)]
    Lua(LuaArgs),

    #[usage(help_heading = "Maintain", display_order = 122)]
    Theme(ThemeArgs),

    #[usage(help_heading = "Maintain", display_order = 125)]
    Omarchy(OmarchyArgs),

    #[usage(help_heading = "Maintain", display_order = 128)]
    Terminfo(TerminfoArgs),

    #[usage(help_heading = "Sessions", display_order = 23)]
    Archive(ArchiveArgs),

    #[usage(help_heading = "Tabs and panes", display_order = 41)]
    Tag(TagArgs),

    /// Bridge stdin/stdout to the local server socket for SSH-stdio transport.
    ///
    /// The remote end of the SSH-stdio transport: `ssh HOST phux
    /// stdio-bridge` gives the dialing side a byte-transparent pipe to the
    /// phux server's Unix socket on HOST — a hub dials `ssh://` linked
    /// machines through it. The bridge neither
    /// parses nor injects bytes; stdout is protocol-only and diagnostics
    /// go to stderr. Exits when either side closes.
    // Hidden: machine-only plumbing invoked as `ssh HOST phux stdio-bridge`.
    #[usage(name = "stdio-bridge", hide)]
    StdioBridge(StdioBridgeArgs),

    /// Answer ssh-agent requests that another client passes on.
    ///
    /// Reads requests and the person's answers from stdin, and writes
    /// questions and the agent's replies to stdout, a line each. Ends with
    /// its stdin.
    // Hidden: the Blood client runs it to serve this machine's ssh-agent.
    #[usage(name = "agent-pipe", hide)]
    AgentPipe(AgentPipeArgs),

    /// Carry one connection to a registered machine's server.
    ///
    /// Calls at a socket that the client listens on, says there in one line
    /// whether it reached the server, and then passes on the frames.
    // Hidden: the Blood desktop app runs one for each connection.
    #[usage(name = "host-pipe", hide)]
    HostPipe(HostPipeArgs),

    /// Open the way to the computer that the targets are on.
    ///
    /// Prints one line of JSON: a socket for that computer's server and the
    /// targets as they are there, or `null` for this computer. The socket
    /// goes when standard input ends.
    // Hidden: `phux mcp` runs one for a tool call that names another computer.
    #[usage(name = "target-pipe", hide)]
    TargetPipe(TargetPipeArgs),

    // Hidden: `phux attach --ssh` runs it over ssh.
    #[usage(name = "bootstrap", hide)]
    Bootstrap(BootstrapArgs),

    #[usage(help_heading = "Machines", display_order = 99)]
    Relay(RelayArgs),

    #[usage(help_heading = "Machines", display_order = 93)]
    Pair(PairArgs),

    #[usage(help_heading = "Machines", display_order = 100)]
    Workload(WorkloadArgs),

    #[usage(help_heading = "Machines", display_order = 101)]
    Fleet(FleetArgs),

    #[usage(alias = "machine", help_heading = "Machines", display_order = 90)]
    Host(HostArgs),

    #[usage(help_heading = "Machines", display_order = 92)]
    Service(ServiceArgs),

    #[usage(help_heading = "Machines", display_order = 96)]
    Policy(PolicyArgs),
    #[usage(help_heading = "Scripting", display_order = 143)]
    Completion(CompletionArgs),

    #[usage(help_heading = "Scripting", display_order = 149)]
    Man(ManArgs),

    #[usage(help_heading = "Scripting", display_order = 141)]
    Mcp(McpArgs),

    #[usage(help_heading = "Scripting", display_order = 142)]
    Skill(SkillArgs),

    #[usage(help_heading = "Maintain", display_order = 111)]
    Doctor(DoctorArgs),

    #[usage(alias = "p")]
    #[usage(help_heading = "Sessions", display_order = 18)]
    Project(ProjectArgs),

    #[usage(help_heading = "Sessions", display_order = 22)]
    Worktree(WorktreeArgs),

    #[usage(help_heading = "Maintain", display_order = 112)]
    Logs(LogsArgs),

    #[usage(help_heading = "Maintain", display_order = 124)]
    Audit(AuditArgs),

    #[usage(alias = "bug")]
    #[usage(help_heading = "Maintain", display_order = 113)]
    Report(ReportArgs),

    // These two only in 2.0, and hidden until it is released. The last 1.x
    // points people here.
    #[cfg(feature = "line2")]
    #[usage(name = "preview-upgrade", hide)]
    PreviewUpgrade(PreviewUpgradeArgs),

    #[cfg(feature = "line2")]
    #[usage(hide)]
    Creator(CreatorArgs),

    #[usage(name = "gen-reference-docs", hide)]
    GenReferenceDocs(GenReferenceDocsArgs),
}
