//! `phux preview-upgrade`: what moving to phux 2.0 would do with what a 1.x
//! phux keeps here.
//!
//! It runs from wherever 2.0 was unpacked, asks no server and starts none,
//! and only reads. What it works on are copies in a private folder, which goes
//! when this ends, however it ends; after `kill -9` the next run removes it.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use phux_client::blocks::Runs;
use phux_config::instance::state_dir_as_found;
use phux_config::socket::{LINE_ONE_SOCKET, default_socket_path};
use phux_server::migrate::Error;
use phux_server::migrate::preview::{Failure, Outcome, Places, Preview, Private, standing};
use tokio::signal::unix::{Signal, SignalKind, signal};

use super::PreviewUpgradeArgs;
use super::json_err::{Refusal, codes};
use crate::exit_codes::{EXIT_FAILURE, EXIT_LOOK};

/// Version of the `--json` document.
const SCHEMA_VERSION: u8 = 1;

pub(crate) fn run(args: PreviewUpgradeArgs, socket: Option<PathBuf>) -> ExitCode {
    let json = args.json;
    match look(args.from, socket) {
        Ok(preview) => print(&preview, json),
        Err(refusal) => refusal.emit(json),
    }
}

fn print(preview: &Preview, json: bool) -> ExitCode {
    if json {
        let mut document = serde_json::json!(preview);
        document["schema_version"] = SCHEMA_VERSION.into();
        // `rest` says it better.
        if let Some(report) = document["report"].as_object_mut() {
            report.remove("not_here");
        }
        outln!("{document:#}");
    } else {
        out!("{preview}");
    }
    match preview.outcome {
        Outcome::Clear => ExitCode::SUCCESS,
        Outcome::Look => ExitCode::from(EXIT_LOOK),
    }
}

fn look(from: Option<PathBuf>, socket: Option<PathBuf>) -> Result<Preview, Refusal> {
    // Only the panes phux opens for the config depend on it, so without one
    // that loads they are reported as panes a person opened.
    let config = phux_config::loader::load().unwrap_or_else(|why| {
        warn!("your config does not load, so it was left out of account: {why}");
        phux_config::Config::default()
    });
    let standing = standing(&config.mirrors, &config.producers);
    if let Some(copy) = from {
        return Preview::of_copy(&copy, &standing).map_err(|why| refusal(&why, &copy));
    }
    let places = places(socket);
    let backups = places.store.with_file_name("backups");
    private(move |private| Preview::of(&places, &standing, private))
        .map_err(|why| refusal(&why, &backups))
}

/// Where the 1.x server on `socket`, or beside a 2.0 one there, keeps its
/// things, by the variables it goes by.
fn places(socket: Option<PathBuf>) -> Places {
    let mut socket = socket.unwrap_or_else(default_socket_path);
    if Runs::at(&socket) == Runs::Two {
        socket.set_file_name(LINE_ONE_SOCKET);
    }
    let mut places = Places::of(&state_dir_as_found(), &socket);
    let moved = |name| std::env::var_os(name).filter(|path| !path.is_empty());
    if let Some(tokens) = moved("PHUX_WS_TOKENS") {
        places.tokens = tokens.into();
    }
    if let Some(keys) = moved("PHUX_WORKLOAD_KEYS") {
        places.keys = keys.into();
    }
    places
}

/// Run `work` with a private folder that is gone afterwards, also when a
/// signal ends this process.
fn private(
    work: impl FnOnce(&Private) -> Result<Preview, Failure> + Send + 'static,
) -> Result<Preview, Failure> {
    let temp = std::env::temp_dir();
    let failed = |doing| {
        let path = temp.clone();
        move |source| Failure::Io {
            doing,
            path,
            source,
        }
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(failed("starting to work in"))?;
    runtime.block_on(async {
        // Before there is anything to remove.
        let mut ends = Ends::new().map_err(failed("watching for Ctrl-C before using"))?;
        let private = Private::create(&temp).map_err(failed("making a private folder in"))?;
        let private = Arc::new(private);
        let worker = Arc::clone(&private);
        let work = tokio::task::spawn_blocking(move || work(&worker));
        tokio::select! {
            code = ends.next() => {
                private.remove();
                // The worker can't be stopped and has nothing left to do.
                std::process::exit(code);
            }
            done = work => done.unwrap_or_else(|panic| std::panic::resume_unwind(panic.into_panic())),
        }
    })
}

/// The signals that end a command, and what it exits with then.
struct Ends([(Signal, i32); 3]);

impl Ends {
    fn new() -> std::io::Result<Self> {
        Ok(Self([
            (signal(SignalKind::interrupt())?, 130),
            (signal(SignalKind::terminate())?, 143),
            (signal(SignalKind::hangup())?, 129),
        ]))
    }

    async fn next(&mut self) -> i32 {
        let [
            (interrupt, on_interrupt),
            (terminate, on_terminate),
            (hangup, on_hangup),
        ] = &mut self.0;
        tokio::select! {
            _ = interrupt.recv() => *on_interrupt,
            _ = terminate.recv() => *on_terminate,
            _ = hangup.recv() => *on_hangup,
        }
    }
}

/// `why` nothing can be said, and what to do. `kept` is where a copy of a
/// damaged store may be, or the copy itself.
fn refusal(why: &Failure, kept: &Path) -> Refusal {
    let (code, remedy) = match why {
        Failure::NoStore(_) => (
            codes::NO_STORE,
            "if phux keeps them elsewhere, run this with the same --socket, PHUX_PROFILE and \
             XDG_STATE_HOME"
                .to_owned(),
        ),
        Failure::NoSpace { .. } => (
            codes::NO_SPACE,
            "nothing was changed; free some space, or set TMPDIR to a folder that has it".to_owned(),
        ),
        Failure::Changing => (
            codes::STORE_CHANGING,
            "nothing was changed; a server may be starting or stopping, so run it again in a moment"
                .to_owned(),
        ),
        Failure::Io { .. } | Failure::Convert(Error::Io(_)) => (
            codes::IO,
            "nothing was changed; put that right and run it again".to_owned(),
        ),
        Failure::Convert(Error::NotACopy) => (
            codes::USAGE_ERROR,
            "leave --from out, and this makes a copy by itself".to_owned(),
        ),
        Failure::Convert(Error::Schema(_)) => (
            codes::STORE_DAMAGED,
            "nothing was changed; look for a newer phux 2.0".to_owned(),
        ),
        Failure::Convert(Error::Rules(_)) => (
            codes::INTERNAL_ERROR,
            "nothing was changed; this is a fault in phux 2.0, so stay on 1.x and report it"
                .to_owned(),
        ),
        Failure::Damaged(_) | Failure::Convert(_) => (codes::STORE_DAMAGED, damaged(kept)),
    };
    // What a store says may hold anything.
    let message = why.to_string().replace(char::is_control, " ");
    Refusal::new(code, message, remedy, EXIT_FAILURE)
}

fn damaged(backups: &Path) -> String {
    let keep =
        "nothing was changed; phux 1.x can't start on these records either, so keep the files";
    if backups.is_dir() {
        return format!("{keep}, and see the backups in {}", backups.display());
    }
    keep.to_owned()
}
