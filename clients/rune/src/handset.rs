//! The phone app under Rune's own platform host (Android).
//!
//! The same Desk, phone form and view the iOS host embeds, with Rune
//! drawing every control and the app answering its own system requests
//! (`HostKind::Rune`).
//!
//! The iOS host keeps pairing, enrollment and saved computers in Swift;
//! here they are Rust, so the Android package carries no app-owned Kotlin.
//! Rune's Android host (`dev.rune.RuneActivity`) owns the surface, input,
//! credentials and links; `clients/rune/android` exports [`run`] through
//! `rune::android_main!`.
//!
//! # The pre-connection shell
//!
//! `identity` is the device key, `store` the saved computers,
//! `pairing` the pairing state machine, `shell` its state and the app
//! loop's hooks, and `view` its screens.
//!
//! The App's state stays the Desk. The shell rides on it, in
//! `Platform::handset`, the native-only part of a phone Desk, rather than
//! in a wrapper state around it: every Desk handler, test and the iOS
//! bridge keep their `Desk` type, and the only Desk-side hooks are that
//! field and one line in the phone view, which draws the shell instead of
//! the terminal while it is shown. With no computer open the Desk is a
//! stand-in that is never listened to, so it never dials. Opening a
//! computer builds its Desk, moves the shell onto it and swaps it in place
//! (`*desk = next`, then `listen` with the kept waker); the old Desk's
//! `Drop` releases its views and drops its client, whose own `Drop` shuts
//! the connection down and joins its driver.

use crate::mobile;

mod identity;
mod pairing;
mod shell;
mod store;
mod view;

pub(crate) use shell::Shell;
pub(crate) use shell::showing;
pub(crate) use view::view;

/// Start the phone app. Returns when the platform host ends it.
pub fn run() {
    // The Desk's destructor closes the connection and releases view leases.
    rune::orderly_exit();
    let app = rune::App::new(spec()).init(initial_state);
    app.on_ime(|desk: &mut mobile::State, event, tx| desk.runtime_ime(event, tx))
        .on_back_gesture(mobile::rune_host::back)
        .on_open_url(shell::open_url)
        .on_frame_drawn(|rt: &rune::Runtime<mobile::State>| rt.state.drawn())
        .on_rest(|desk: &mut mobile::State, _| crate::features::on_rest(desk))
        .run();
}

/// The phone's spec, with the shell's setup and poll around the Desk's.
fn spec() -> rune::AppSpec<mobile::State> {
    let mut spec = mobile::spec();
    spec.setup = Some(shell::setup);
    spec.poll = Some(poll);
    // In-process answers to the phone's system requests (`mobile::rune_host`).
    spec.on_key = Some(mobile::rune_host::key);
    spec
}

/// The shell's poll (pairing results, then the Desk's own poll), then what
/// the phone asked of its system since. Both run every tick: one changing
/// must not starve the other, and the Desk is polled once.
fn poll(desk: &mut mobile::State, clock: f64, tx: &mut rune::Tx) -> bool {
    let shell = shell::poll(desk, clock, tx);
    let host = mobile::rune_host::serve(desk, tx);
    shell || host
}

/// The computer opened last, else the welcome.
fn initial_state() -> mobile::State {
    shell::launch(store::Store::system())
}

#[cfg(test)]
mod tests;
