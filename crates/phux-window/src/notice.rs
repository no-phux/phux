//! Telling whoever sits at a screen that it is used from elsewhere.

use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
use linux::Shown;
#[cfg(target_os = "macos")]
use mac::Shown;

/// Somebody began to look, or did something there.
pub(crate) const SEEN: &str = "phux: somebody looks at this screen";
pub(crate) const USED: &str = "phux: this screen is being controlled";
/// It is taken down once nothing was done for this long.
const QUIET: Duration = Duration::from_secs(10);
/// No desktop takes longer to show it, and nobody's hands wait for one.
const ANSWERS_WITHIN: Duration = Duration::from_millis(500);

/// A notification that is there as long as somebody uses the screen.
#[derive(Debug, Default)]
pub(crate) struct Notice {
    shown: Shown,
    /// What is up.
    says: Option<&'static str>,
    ends: Option<Instant>,
}

impl Notice {
    /// When it is to be taken down.
    pub(crate) const fn ends(&self) -> Option<Instant> {
        self.ends
    }

    /// Say what is done there, or why nothing is. That somebody looks is not said
    /// in place of what they do.
    pub(crate) async fn says(&mut self, text: &'static str) {
        self.ends = Some(Instant::now() + QUIET);
        let is_said = self.says.is_some_and(|up| up == text || text == SEEN);
        if !is_said {
            self.says = Some(text);
            self.shown.tells(text).await;
        }
    }

    /// Take it down.
    pub(crate) async fn closes(&mut self) {
        self.ends = None;
        self.says = None;
        self.shown.closes().await;
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::collections::HashMap;

    use zbus::{Connection, Variant};

    use super::ANSWERS_WITHIN;

    const NAME: &str = "org.freedesktop.Notifications";
    const PATH: &str = "/org/freedesktop/Notifications";

    #[derive(Debug, Default)]
    pub(super) struct Shown {
        bus: Option<Connection>,
        /// The one that is up.
        id: Option<u32>,
    }

    impl Shown {
        pub(super) async fn tells(&mut self, text: &str) {
            match tokio::time::timeout(ANSWERS_WITHIN, self.notify(text)).await {
                Ok(Ok(id)) => self.id = Some(id),
                Ok(Err(why)) => tracing::warn!(%why, "the desktop shows no notice"),
                Err(_) => tracing::warn!("the desktop shows no notice in time"),
            }
        }

        async fn notify(&mut self, text: &str) -> zbus::Result<u32> {
            let bus = match &self.bus {
                Some(bus) => bus.clone(),
                None => self.bus.insert(Connection::session().await?).clone(),
            };
            // It stays until it is closed.
            let urgency = HashMap::from([("urgency", Variant::U8(0))]);
            let none = Vec::<&str>::new();
            // In place of the one that is up.
            let up = self.id.unwrap_or(0);
            let said = ("phux", up, "", text, "", none, urgency, 0_i32);
            let id = bus.call_method(Some(NAME), PATH, Some(NAME), "Notify", &said);
            id.await?.body().deserialize()
        }

        pub(super) async fn closes(&mut self) {
            if let (Some(bus), Some(id)) = (&self.bus, self.id.take()) {
                let id = (id,);
                let closed =
                    bus.call_method(Some(NAME), PATH, Some(NAME), "CloseNotification", &id);
                // A person may have closed it already.
                let _ = tokio::time::timeout(ANSWERS_WITHIN, closed).await;
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use tokio::process::Command;

    /// The text is an argument, so nothing in it is read as a script.
    const SHOWS: [&str; 6] = [
        "-e",
        "on run argv",
        "-e",
        "display notification (item 1 of argv) with title \"phux\"",
        "-e",
        "end run",
    ];

    #[derive(Debug, Default)]
    pub(super) struct Shown;

    #[expect(
        clippy::needless_pass_by_ref_mut,
        reason = "Linux keeps which one it is"
    )]
    impl Shown {
        pub(super) async fn tells(&mut self, text: &str) {
            let mut shows = Command::new("/usr/bin/osascript");
            let said = shows.args(SHOWS).arg(text).output();
            if let Ok(Err(why)) = tokio::time::timeout(super::ANSWERS_WITHIN, said).await {
                tracing::warn!(%why, "the desktop shows no notice");
            }
        }

        /// macOS takes them down itself.
        #[expect(clippy::unused_async, reason = "on Linux it is asked to")]
        pub(super) async fn closes(&mut self) {}
    }
}
