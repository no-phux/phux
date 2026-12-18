//! The phone app under Rune's own platform host (Android): the same Desk,
//! phone form and view the iOS host embeds, with Rune drawing every control
//! and the app answering its own system requests ([`HostKind::Rune`]).
//!
//! The iOS host keeps pairing, enrollment and saved computers in Swift;
//! here they are Rust, so the Android package carries no app-owned Kotlin.
//! Rune's Android host (`dev.rune.RuneActivity`) owns the surface, input,
//! credentials and links; `clients/rune/android` exports [`run`] through
//! `rune::android_main!`.

use crate::mobile::{self, Configuration, HostKind, State};

/// Start the phone app. Returns when the platform host ends it.
pub fn run() {
    // The Desk's destructor closes the connection and releases view leases.
    rune::orderly_exit();
    let app = rune::App::new(mobile::spec()).init(initial_state);
    app.on_ime(|desk: &mut State, event, tx| desk.runtime_ime(event, tx))
        .on_open_url(|desk: &mut State, url, tx| desk.open_from_system(url, tx))
        .on_frame_drawn(|rt: &rune::Runtime<State>| rt.state.drawn())
        .on_rest(|desk: &mut State, _| crate::features::on_rest(desk))
        .run();
}

/// The computer to open at launch. Development only: a configuration in
/// `PHUX_HANDSET_CONFIG` (JSON, as the iOS host hands its bridge).
fn initial_state() -> State {
    let configuration = std::env::var("PHUX_HANDSET_CONFIG")
        .ok()
        .and_then(|raw| serde_json::from_str::<Configuration>(&raw).ok());
    let target = configuration
        .and_then(|configuration| configuration.target_with_identity(None).ok())
        .unwrap_or_else(|| phux_client_runtime::Target::uds("/nonexistent"));
    mobile::with_host(target, None, HostKind::Rune)
}
