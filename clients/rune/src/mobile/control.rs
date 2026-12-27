//! The floating controls the native host draws as Liquid Glass.

/// A floating phone control that Rune lays out, names and acts for, and the
/// native host draws: Liquid Glass must own its content, or it would blur
/// Rune's own label beneath it. Rune keeps an empty, labelled box of the
/// same size in its place, so layout, hit testing and its accessibility
/// node are unchanged; a tap on the native control runs that node's press.
#[derive(Clone, Debug, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts about one control, not states of one machine"
)]
pub(crate) struct Control {
    /// The Rune element's key, which the host's tap names back.
    pub key: String,
    /// The accessible name, which `VoiceOver` reads.
    pub label: String,
    /// Visible text beside the symbol; none for a round symbol button.
    pub title: Option<String>,
    /// A second, smaller line under the title, in its own colour.
    pub subtitle: Option<(String, rune::Color)>,
    /// Text starts at the leading edge with the symbol trailing, as a
    /// navigation title does; otherwise symbol and title are centred.
    pub leading: bool,
    /// An SF Symbol name.
    pub symbol: &'static str,
    pub enabled: bool,
    /// Whether the ground it sits on is dark, for the glass's appearance.
    pub dark: bool,
    /// Its symbol and title colour, linear.
    pub ink: rune::Color,
    /// A dot on its upper trailing shoulder (Back's and the Inbox's, when something needs you).
    pub badge: Option<rune::Color>,
    /// The surface paints this control; `UIKit` hosts its touch and AX target.
    pub painted: bool,
}

impl Control {
    /// The shared hit target with a face supplied by `UIKit`.
    pub(crate) fn glass(
        key: &str,
        label: &str,
        symbol: &'static str,
        dark: bool,
        ink: rune::Color,
    ) -> Self {
        Self {
            symbol,
            dark,
            ink,
            painted: false,
            ..Self::painted(key, label, true)
        }
    }

    pub(crate) fn painted(key: &str, label: &str, enabled: bool) -> Self {
        Self {
            key: key.to_owned(),
            label: label.to_owned(),
            title: None,
            subtitle: None,
            leading: false,
            symbol: "",
            enabled,
            dark: false,
            ink: rune::Color::TRANSPARENT,
            badge: None,
            painted: true,
        }
    }
}
