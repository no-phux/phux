//! The 2.0 block model beside the 1.x records.
//!
//! Nothing reads the model. Each stored change is repeated in it and the two
//! are compared, to find where 1.x, its reader or the model is wrong before
//! anything depends on it.
//!
//! A release does this only while the `block-model` lab is on. It looks at
//! what changed, logs a difference and reads the model again. A debug build
//! always does it, and looks at everything while there is little: a test fails
//! at once, and a server someone uses logs the difference and goes on without
//! the model.

#[cfg(test)]
impl super::ServerState {
    /// Whether nothing has differed so far.
    pub(crate) const fn block_model_is_followed(&self) -> bool {
        !matches!(self.sessions.blocks, Beside::Ended(_))
    }
}

#[cfg(test)]
mod tests {
    use phux_core::{Actor, Attrs, Op, SessionLifetime};

    use super::{Beside, configure_block_model};
    use crate::state::ServerState;

    fn lab(on: bool) {
        let mut config = phux_config::Config::default();
        let id = phux_config::labs::BLOCK_MODEL.to_owned();
        config.labs.flags.insert(id, on);
        configure_block_model(&config);
    }

    /// Change something, and say how the model is then.
    fn change(state: &mut ServerState, name: &str) -> Result<String, String> {
        let op = Op::SessionCreate {
            name: name.to_owned(),
            lifetime: SessionLifetime::Persistent,
            attrs: Attrs::default(),
            resource: None,
        };
        let made = state.commit(op, &Actor::owner());
        made.map_err(|refused| refused.to_string())?;
        Ok(format!("{:?}", state.sessions.blocks))
    }

    #[test]
    fn off_and_on_brings_an_ended_model_back_however_quiet_it_was() -> Result<(), String> {
        let mut state = ServerState::new();
        lab(true);
        state.sessions.blocks = Beside::ended();
        assert_eq!(change(&mut state, "one")?, "Ended");
        // Said again, it was on all along.
        lab(true);
        assert_eq!(change(&mut state, "two")?, "Ended");
        lab(false);
        lab(true);
        assert_eq!(change(&mut state, "three")?, "On");
        assert_eq!(change(&mut state, "four")?, "On");
        lab(false);
        Ok(())
    }
}
