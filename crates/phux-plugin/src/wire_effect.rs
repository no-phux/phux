//! Strict effect decoding. Serde's internally-tagged unit variants ignore extra
//! fields even with `deny_unknown_fields`. A struct-shaped `read_panes` wire variant
//! closes that gap while retaining the public `Effect::ReadPanes` unit API.
use crate::wire::{Effect, PickItem, PluginPanePlacement, ResizeDirection};
use serde::{Deserialize, Deserializer};

#[derive(Deserialize)]
#[serde(tag = "effect", rename_all = "snake_case", deny_unknown_fields)]
enum EffectInput {
    Pick {
        title: String,
        items: Vec<PickItem>,
    },
    Input {
        title: String,
        #[serde(default)]
        initial: String,
    },
    ReadPanes {},
    ReadScreen {},
    ListPaths {
        query: String,
    },
    FocusPane {
        pane: String,
    },
    ResizePane {
        direction: ResizeDirection,
        amount: u16,
    },
    OpenPane {
        pane: String,
        placement: PluginPanePlacement,
    },
    ClosePane {
        handle: String,
    },
    Paste {
        text: String,
    },
    Notify {
        message: String,
        #[serde(default)]
        error: bool,
    },
}

impl<'de> Deserialize<'de> for Effect {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let input = EffectInput::deserialize(deserializer)?;
        Ok(match input {
            EffectInput::Pick { title, items } => Self::Pick { title, items },
            EffectInput::Input { title, initial } => Self::Input { title, initial },
            EffectInput::ReadPanes {} => Self::ReadPanes,
            EffectInput::ReadScreen {} => Self::ReadScreen,
            EffectInput::ListPaths { query } => Self::ListPaths { query },
            EffectInput::FocusPane { pane } => Self::FocusPane { pane },
            EffectInput::ResizePane { direction, amount } => Self::ResizePane { direction, amount },
            EffectInput::OpenPane { pane, placement } => Self::OpenPane { pane, placement },
            EffectInput::ClosePane { handle } => Self::ClosePane { handle },
            EffectInput::Paste { text } => Self::Paste { text },
            EffectInput::Notify { message, error } => Self::Notify { message, error },
        })
    }
}
