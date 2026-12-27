//! The process that is the server, until the system asks it to end.

use std::path::PathBuf;
use std::sync::Arc;

use phux_config::loader;
use phux_resource::creator::Creator;
use phux_terminal_api::TerminalEngineFactory;

use super::{Again, Config, Error, Interpreter, Programs, serve};
use crate::telemetry::run_log_rotation_task;

/// Be the server process: serve on this thread until the system asks it to
/// end, and say what goes wrong on stderr.
///
/// It follows the person's config, and like 1.x it does not start with a broken
/// one.
///
/// # Errors
///
/// [`enum@Error`].
pub fn run(
    dir: PathBuf,
    name: String,
    engine: Arc<dyn TerminalEngineFactory>,
    again: Again,
    creators: Vec<Arc<dyn Creator>>,
    programs: Programs,
    interpreter: Interpreter,
) -> Result<(), Error> {
    // Only fails when there is one already, which is then as good.
    drop(
        tracing_subscriber::fmt()
            .with_writer(std::io::stderr)
            .with_max_level(tracing::Level::INFO)
            .try_init(),
    );
    let theirs = loader::load().map_err(|why| Error::Config {
        path: loader::config_path(),
        why,
    })?;
    until_signal(Config {
        name,
        creators,
        programs,
        interpreter: Some(interpreter),
        again: Some(again),
        ..Config::of(&theirs, dir, engine)
    })
}

/// Serve on this thread until the system asks it to end.
///
/// # Errors
///
/// [`enum@Error`].
pub fn until_signal(config: Config) -> Result<(), Error> {
    use tokio::signal::unix::{SignalKind, signal};

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let stop = config.stop.clone();
    tokio::task::LocalSet::new().block_on(&runtime, async move {
        let (mut term, mut int) = (
            signal(SignalKind::terminate())?,
            signal(SignalKind::interrupt())?,
        );
        tokio::task::spawn_local(async move {
            tokio::select! {
                _ = term.recv() => {}
                _ = int.recv() => {}
            }
            stop.cancel();
        });
        tokio::spawn(run_log_rotation_task());
        serve(config).await
    })
}
