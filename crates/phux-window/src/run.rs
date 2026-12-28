//! The program that holds them all.

use std::path::{Path, PathBuf};

use phux_core::block::Opaque;
use phux_resource::creator::{Start, status_line};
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

impl Kind for Windows {
    const FOLDER: &'static str = "windows";

    fn declaration(&self) -> Value {
        declaration()
    }

    fn note(&self, options: &Opaque) -> Option<String> {
        // Everyone in the session reads it. What the program is given may be
        // for nobody else.
        let Options { argv, .. } = serde_json::from_slice(&options.bytes).ok()?;
        let name = Path::new(argv.first()?).file_name()?;
        status_line(&name.to_string_lossy())
    }

    fn whole(&self, options: &Opaque) -> Option<String> {
        let Options { argv, .. } = serde_json::from_slice(&options.bytes).ok()?;
        Some(phux_core::escape_command(&argv))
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
}
