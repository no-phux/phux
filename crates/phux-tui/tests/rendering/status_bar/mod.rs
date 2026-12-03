//! Widget contracts and the composed, shipped status-bar lineup.

mod shipped_status_bar;
mod widgets;

/// A window named `name`, active or not, with nothing else set.
fn win(name: &str, active: bool) -> phux_tui::render::chrome::status_bar::widgets::WindowInfo {
    phux_tui::render::chrome::status_bar::widgets::WindowInfo {
        name: name.to_owned(),
        active,
        ..Default::default()
    }
}
