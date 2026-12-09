//! The `Command` enum every verb is declared in, one `Args` struct per
//! verb in the modules below, grouped by the help heading they list under.

mod agents;
mod attach;
mod clipboard;
mod credentials;
mod git;
mod machines;
mod maintain;
mod more;
mod open_url;
mod options;
mod pane_input;
mod pane_read;
mod panes;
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
pub(crate) use self::credentials::*;
pub(crate) use self::git::*;
pub(crate) use self::machines::*;
pub(crate) use self::maintain::*;
pub(crate) use self::more::*;
pub(crate) use self::open_url::*;
pub(crate) use self::options::*;
pub(crate) use self::pane_input::*;
pub(crate) use self::pane_read::*;
pub(crate) use self::panes::*;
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
    #[usage(help_heading = "Scripting", display_order = 147, surface = "extended")]
    RuntimeInfo(RuntimeInfoArgs),
    #[usage(alias = "a")]
    #[usage(help_heading = "Sessions", display_order = 10)]
    Attach(AttachArgs),

    #[usage(
        help_heading = "Tabs and panes",
        display_order = 50,
        surface = "extended"
    )]
    Native(super::native_terminal::NativeArgs),

    #[usage(help_heading = "Machines", display_order = 91)]
    Server(ServerArgs),

    #[usage(alias = "list")]
    #[usage(help_heading = "Sessions", display_order = 12)]
    Ls(LsArgs),

    #[usage(help_heading = "Scripting", display_order = 148, surface = "extended")]
    Whoami(WhoamiArgs),

    #[usage(help_heading = "Maintain", display_order = 117)]
    Version(VersionArgs),

    #[usage(help_heading = "Maintain", display_order = 110)]
    Status(StatusArgs),

    #[usage(help_heading = "Maintain", display_order = 126, surface = "extended")]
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
    #[usage(
        help_heading = "Tabs and panes",
        display_order = 44,
        surface = "extended"
    )]
    InsertPane(InsertPaneArgs),

    #[usage(help_heading = "Tabs and panes", display_order = 38)]
    Mv(MvArgs),

    #[usage(name = "swap-pane")]
    #[usage(
        help_heading = "Tabs and panes",
        display_order = 43,
        surface = "extended"
    )]
    SwapPane(SwapPaneArgs),

    #[usage(
        help_heading = "Tabs and panes",
        display_order = 45,
        surface = "extended"
    )]
    Slot(SlotArgs),

    #[usage(help_heading = "Tabs and panes", display_order = 37)]
    Resize(ResizeArgs),

    #[usage(name = "open-url")]
    #[usage(
        help_heading = "Tabs and panes",
        display_order = 49,
        surface = "extended"
    )]
    OpenUrl(OpenUrlArgs),

    #[usage(
        help_heading = "Tabs and panes",
        display_order = 51,
        surface = "extended"
    )]
    Clipboard(ClipboardArgs),

    #[usage(help_heading = "Sessions", display_order = 15)]
    Detach(DetachArgs),

    #[usage(help_heading = "Agents", display_order = 70, surface = "extended")]
    Take(TakeArgs),

    #[usage(help_heading = "Agents", display_order = 71, surface = "extended")]
    Give(GiveArgs),

    #[usage(help_heading = "Agents", display_order = 63)]
    Signal(SignalArgs),

    #[usage(help_heading = "Agents", display_order = 74, surface = "extended")]
    Notify(NotifyArgs),

    #[usage(help_heading = "Agents", display_order = 75, surface = "extended")]
    NotifyMode(NotifyModeArgs),

    #[usage(help_heading = "Agents", display_order = 76, surface = "extended")]
    Seen(SeenArgs),

    #[usage(help_heading = "Agents", display_order = 64)]
    Mission(MissionArgs),

    #[usage(help_heading = "Agents", display_order = 65)]
    Mail(MailArgs),

    #[usage(help_heading = "Agents", display_order = 73, surface = "extended")]
    Chat(super::chat::ChatArgs),

    #[usage(help_heading = "Agents", display_order = 66)]
    Claim(ClaimArgs),

    #[usage(help_heading = "Agents", display_order = 67)]
    Approvals(ApprovalsArgs),

    #[usage(help_heading = "Agents", display_order = 79, surface = "extended")]
    Credentials(CredentialsArgs),

    #[usage(help_heading = "Agents", display_order = 77, surface = "extended")]
    Approve(ApproveArgs),

    #[usage(help_heading = "Agents", display_order = 78, surface = "extended")]
    Deny(DenyArgs),

    #[usage(help_heading = "Maintain", display_order = 115)]
    Update(UpdateArgs),

    #[usage(help_heading = "Maintain", display_order = 120, surface = "extended")]
    Channel(ChannelArgs),

    #[usage(help_heading = "Maintain", display_order = 116)]
    Upgrade(UpgradeArgs),

    #[usage(help_heading = "Sessions", display_order = 16)]
    Rename(RenameArgs),

    #[usage(
        help_heading = "Tabs and panes",
        display_order = 46,
        surface = "extended"
    )]
    Lock(LockArgs),

    #[usage(
        help_heading = "Tabs and panes",
        display_order = 47,
        surface = "extended"
    )]
    Unlock(UnlockArgs),

    #[usage(help_heading = "Sessions", display_order = 14)]
    Rm(RmArgs),

    #[usage(help_heading = "Sessions", display_order = 20, surface = "extended")]
    Relaunch(RelaunchArgs),

    #[usage(help_heading = "Sessions", display_order = 17)]
    Restore(RestoreArgs),

    #[usage(
        help_heading = "Tabs and panes",
        display_order = 52,
        surface = "extended"
    )]
    Reopen(ReopenArgs),

    #[usage(help_heading = "Sessions", display_order = 21, surface = "extended")]
    Organize(OrganizeArgs),

    #[usage(help_heading = "Tabs and panes", display_order = 31)]
    Snapshot(SnapshotArgs),

    #[usage(name = "send-keys")]
    #[usage(help_heading = "Tabs and panes", display_order = 32)]
    SendKeys(SendKeysArgs),

    #[usage(
        help_heading = "Tabs and panes",
        display_order = 40,
        surface = "extended"
    )]
    Upload(UploadArgs),

    #[usage(help_heading = "Machines", display_order = 97, surface = "extended")]
    Download(DownloadArgs),

    #[usage(help_heading = "Machines", display_order = 94)]
    Cp(CpArgs),

    #[usage(
        help_heading = "Tabs and panes",
        display_order = 48,
        surface = "extended"
    )]
    Git(GitArgs),

    #[usage(help_heading = "Machines", display_order = 95)]
    Forward(ForwardArgs),

    #[usage(help_heading = "Machines", display_order = 98, surface = "extended")]
    Share(super::share::ShareArgs),

    #[usage(help_heading = "Tabs and panes", display_order = 33)]
    Paste(PasteArgs),

    #[usage(help_heading = "Tabs and panes", display_order = 35)]
    Wait(WaitArgs),

    #[usage(help_heading = "Tabs and panes", display_order = 36)]
    Watch(WatchArgs),

    #[usage(
        help_heading = "Tabs and panes",
        display_order = 42,
        surface = "extended"
    )]
    On(OnArgs),

    #[usage(help_heading = "Scripting", display_order = 146, surface = "extended")]
    Resource(ResourceArgs),

    #[usage(help_heading = "Scripting", display_order = 145, surface = "extended")]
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

    #[usage(help_heading = "Agents", display_order = 72, surface = "extended")]
    Pick(PickArgs),

    #[usage(help_heading = "Agents", display_order = 60)]
    Agent(AgentArgs),

    #[usage(help_heading = "Tabs and panes", display_order = 34)]
    Run(RunArgs),

    #[usage(help_heading = "Maintain", display_order = 114)]
    Config(ConfigArgs),

    #[usage(help_heading = "Maintain", display_order = 123, surface = "extended")]
    Migrate(MigrateArgs),

    #[usage(help_heading = "Maintain", display_order = 121, surface = "extended")]
    Plugin(PluginArgs),

    #[usage(help_heading = "Maintain", display_order = 127, surface = "extended")]
    Lua(LuaArgs),

    #[usage(help_heading = "Maintain", display_order = 122, surface = "extended")]
    Theme(ThemeArgs),

    #[usage(help_heading = "Maintain", display_order = 125, surface = "extended")]
    Omarchy(OmarchyArgs),

    #[usage(help_heading = "Maintain", display_order = 128, surface = "extended")]
    Terminfo(TerminfoArgs),

    #[usage(help_heading = "Sessions", display_order = 23, surface = "extended")]
    Archive(ArchiveArgs),

    #[usage(
        help_heading = "Tabs and panes",
        display_order = 41,
        surface = "extended"
    )]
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

    // Hidden: `phux attach --ssh` runs it over ssh.
    #[usage(name = "bootstrap", hide)]
    Bootstrap(BootstrapArgs),

    #[usage(help_heading = "Machines", display_order = 99, surface = "extended")]
    Relay(RelayArgs),

    #[usage(help_heading = "Machines", display_order = 93)]
    Pair(PairArgs),

    #[usage(help_heading = "Machines", display_order = 100, surface = "extended")]
    Workload(WorkloadArgs),

    #[usage(alias = "machine", help_heading = "Machines", display_order = 90)]
    Host(HostArgs),

    #[usage(help_heading = "Machines", display_order = 92)]
    Service(ServiceArgs),

    #[usage(help_heading = "Machines", display_order = 96, surface = "extended")]
    Policy(PolicyArgs),
    #[usage(help_heading = "Scripting", display_order = 143)]
    Completion(CompletionArgs),

    #[usage(help_heading = "Scripting", display_order = 149, surface = "extended")]
    Man(ManArgs),

    #[usage(help_heading = "Scripting", display_order = 141)]
    Mcp(McpArgs),

    #[usage(help_heading = "Scripting", display_order = 142)]
    Skill(SkillArgs),

    /// Capture an idea
    ///
    /// TEXT is written to the local ideas spool first, then signed and posted
    /// to `https://ingest.phux.sh/ideas/capture`. Success prints the capture
    /// id. A network failure leaves the idea queued; the next `phux idea`
    /// sends it with the same idempotency key and a fresh signature.
    /// `--flush` sends queued ideas and does not capture a new one.
    ///
    /// `--private` ensures the body contains the `#private` tag.
    ///
    /// `PHUX_IDEAS_KEY_ID` and `PHUX_IDEAS_KEY` are read from
    /// `$XDG_CONFIG_HOME/phux/ops.env` (`~/.config/phux/ops.env` when
    /// `XDG_CONFIG_HOME` is unset). `PHUX_IDEAS_KEY_ID` is the key id, for
    /// example `cli-mbp`. `PHUX_IDEAS_KEY` is 64 hex characters: the 32-byte
    /// HMAC secret. The secret is never printed.
    // Maintainer capture into phux ops; hidden from public help.
    #[usage(
        hide,
        example = "phux idea \"ship the spool before the post\"",
        example = "phux idea --private \"keep this off the triage model\"",
        example = "phux idea --flush"
    )]
    Idea(IdeaArgs),

    #[usage(help_heading = "Maintain", display_order = 111)]
    Doctor(DoctorArgs),

    #[usage(alias = "p")]
    #[usage(help_heading = "Sessions", display_order = 18)]
    Project(ProjectArgs),

    #[usage(help_heading = "Sessions", display_order = 22, surface = "extended")]
    Worktree(WorktreeArgs),

    #[usage(help_heading = "Maintain", display_order = 112)]
    Logs(LogsArgs),

    #[usage(help_heading = "Maintain", display_order = 124, surface = "extended")]
    Audit(AuditArgs),

    #[usage(alias = "bug")]
    #[usage(help_heading = "Maintain", display_order = 113)]
    Report(ReportArgs),

    #[usage(name = "gen-reference-docs", hide)]
    GenReferenceDocs(GenReferenceDocsArgs),
}
