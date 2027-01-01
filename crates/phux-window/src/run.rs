//! The program that holds them all.

use std::path::{Path, PathBuf};

use phux_core::block::Opaque;
use phux_resource::creator::{Start, StartSummary};
use phux_tile::{Kind, Order, Voice, tidy};
use serde_json::Value;
use tokio::sync::mpsc;

use crate::declare::{Options, declaration};
use crate::desk;

/// Hold the programs with windows of the server at `socket` until none is left.
/// If another program does that already, there is nothing to do.
///
/// # Errors
///
/// It cannot keep its files beside the socket, or the server says no.
pub async fn run(socket: &Path) -> Result<(), String> {
    let kind = Windows {
        socket: socket.to_owned(),
    };
    phux_tile::run(socket, kind).await
}

struct Windows {
    #[cfg_attr(
        target_os = "macos",
        expect(dead_code, reason = "only what runs in a screen of its own is told")
    )]
    socket: PathBuf,
}

/// Everyone in the session reads the program's name and its folder, and nothing
/// else of this.
fn summary(options: Options) -> StartSummary {
    let is_empty = options.argv.is_empty();
    StartSummary {
        argv: options.argv,
        directory: options.cwd,
        whole: is_empty.then(|| "an empty screen, for what others start on it".to_owned()),
        ..StartSummary::default()
    }
    .sets(options.env)
}

impl Kind for Windows {
    const FOLDER: &'static str = "windows";

    fn declaration(&self) -> Value {
        declaration()
    }

    fn review(&self, _: &str, saved: Opaque, _: Option<&Opaque>) -> (Opaque, StartSummary) {
        let options = serde_json::from_slice(&saved.bytes);
        let summary = options.map_or_else(|_| StartSummary::default(), summary);
        (saved, summary)
    }

    fn begin(
        &self,
        start: Start,
        home: PathBuf,
        voice: Voice,
        told: mpsc::UnboundedReceiver<Order>,
    ) {
        #[cfg(target_os = "linux")]
        let socket = self.socket.clone();
        tokio::task::spawn_local(async move {
            #[cfg(target_os = "linux")]
            let said = if start.flavor.as_str() == crate::declare::APP {
                crate::linux::app::lives(&start, &home, &socket, &voice, told).await
            } else {
                desk::lives(&start, &home, &voice, told).await
            };
            #[cfg(target_os = "macos")]
            let said = desk::lives(&start, &home, &voice, told).await;
            tidy(&home).await;
            voice.say(said);
        });
    }

    #[cfg(target_os = "macos")]
    fn is_spent(&self) -> bool {
        crate::mac::allowed::is_refused()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_that_a_program_is_started_with_is_said() -> Result<(), serde_json::Error> {
        let said = serde_json::json!({
            "argv": ["vi", "a b"], "cwd": "/work", "env": {"LD_PRELOAD": "/x.so"},
        });
        let summary = summary(serde_json::from_value(said)?);
        assert_eq!(summary.argv, ["vi", "a b"]);
        assert_eq!(summary.directory.as_deref(), Some(Path::new("/work")));
        assert_eq!(summary.env_names, ["LD_PRELOAD"]);
        assert_eq!(summary.whole.as_deref(), Some("sets LD_PRELOAD=/x.so"));
        assert_eq!(summary.note, None);
        Ok(())
    }
}
