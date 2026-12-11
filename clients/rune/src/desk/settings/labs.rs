//! Developer mode and labs: switches Settings writes back to config.toml,
//! where the server, the terminal UI and the CLI read the same keys. Labs
//! are listed for everyone; developer mode is observability (the
//! performance overlay), never a gate on them.

use phux_config_core::LabsCfg;
use phux_config_core::labs::{Lab, PREDICTIVE_ECHO};

use super::super::{Desk, NoticeKind};

impl Desk {
    /// Developer mode on or off, saved to `[developer] mode` in config.toml
    /// so the terminal UI and `phux config labs` see the same switch.
    pub fn toggle_developer_mode(&mut self) {
        self.refresh_labs();
        let on = !self.developer_mode;
        if !self.save_to_file("developer.mode", Some(on)) {
            return;
        }
        self.developer_mode = on;
        crate::perf::show_hud(on);
    }

    /// Re-read `[developer]` and `[labs]` from config.toml, which the terminal
    /// UI and `phux config labs` change too, so Settings shows and flips what
    /// the file holds now. A file that does not load keeps what is shown.
    /// Tests never read the real file.
    pub(crate) fn refresh_labs(&mut self) {
        if cfg!(test) {
            return;
        }
        if let Ok(config) = phux_config_core::loader::load_client() {
            let echo = config.predictive_echo();
            self.adopt_labs(config.developer.mode, config.labs, echo);
        }
    }

    /// Take developer mode and the labs as the file now has them.
    pub(crate) fn adopt_labs(
        &mut self,
        developer_mode: bool,
        labs: LabsCfg,
        predictive_echo: Option<bool>,
    ) {
        self.developer_mode = developer_mode;
        self.labs = labs;
        self.predictive_echo = predictive_echo;
        crate::perf::show_hud(developer_mode);
        crate::features::before_poll(self);
    }

    /// The explicit choice, including the legacy predictive-echo key.
    pub(crate) fn lab_choice(&self, lab: &Lab) -> Option<bool> {
        // The effective explicit choice includes the legacy [experimental]
        // key. The first tap must disable an existing opt-in, not save it again.
        if lab.id == PREDICTIVE_ECHO {
            return self.predictive_echo;
        }
        self.labs.get(lab.id)
    }

    /// Whether `lab` is on here: the file's choice, else its default. A lab
    /// that decides per use (predictive echo) reads off until chosen.
    pub fn lab_on(&self, lab: &Lab) -> bool {
        self.lab_choice(lab).or(lab.default).unwrap_or(false)
    }

    /// Flip `lab` and save it under `[labs]` in config.toml, where every
    /// part of phux reads it.
    pub fn toggle_lab(&mut self, lab: &'static Lab) {
        self.refresh_labs();
        self.set_lab(lab, !self.lab_on(lab));
    }

    pub(crate) fn set_lab(&mut self, lab: &'static Lab, on: bool) {
        if !self.save_to_file(&format!("labs.{}", lab.id), Some(on)) {
            return;
        }
        self.labs.flags.insert(lab.id.to_owned(), on);
        if lab.id == PREDICTIVE_ECHO {
            self.predictive_echo = Some(on);
        }
        crate::features::before_poll(self);
    }

    /// Write one boolean key of config.toml (`None` removes it), keeping the
    /// rest of the file. False, with the reason said, when it did not save.
    /// Tests never write the real file.
    fn save_to_file(&mut self, key: &str, value: Option<bool>) -> bool {
        if cfg!(test) {
            return true;
        }
        let edit = value.map_or(phux_config::settings::Edit::Unset, |on| {
            phux_config::settings::Edit::Set(toml::Value::Boolean(on))
        });
        let path = phux_config_core::loader::config_path();
        match phux_config::settings::write_edit(&path, key, edit) {
            Ok(_) => true,
            Err(err) => {
                self.say(NoticeKind::Error, format!("Couldn't save {key}: {err}"));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn predictive_echo_reads_as_the_phone_runs_it() {
        let lab = phux_config_core::labs::LABS
            .iter()
            .find(|lab| lab.id == PREDICTIVE_ECHO)
            .unwrap();
        let mut desk = crate::test_support::window();
        assert!(
            !desk.lab_on(lab),
            "this computer's terminals wait for the echo"
        );
        desk.native = Some(crate::mobile::Platform::test());
        assert!(!desk.lab_on(lab), "unset, the phone waits for the echo too");
        desk.toggle_lab(lab);
        assert_eq!(desk.predictive_echo, Some(true));
        assert!(desk.lab_on(lab));
    }

    #[test]
    fn predictive_echo_labs_honors_legacy_choices_and_labs_precedence() {
        let lab = phux_config_core::labs::lab(PREDICTIVE_ECHO).unwrap();
        for (source, expected) in [
            ("", false),
            ("[experimental]\npredictive-echo = true", true),
            ("[experimental]\npredictive-echo = false", false),
            (
                "[experimental]\npredictive-echo = true\n[labs]\npredictive-echo = false",
                false,
            ),
            (
                "[experimental]\npredictive-echo = false\n[labs]\npredictive-echo = true",
                true,
            ),
        ] {
            let config: phux_config_core::ClientConfig = toml::from_str(source).unwrap();
            let echo = config.predictive_echo();
            let mut desk = crate::test_support::window();
            desk.native = Some(crate::mobile::Platform::test());
            desk.adopt_labs(config.developer.mode, config.labs, echo);
            assert_eq!(desk.lab_on(lab), expected, "{source}");
            desk.toggle_lab(lab);
            assert_eq!(desk.predictive_echo, Some(!expected), "{source}");
            assert_eq!(desk.lab_on(lab), !expected, "{source}");
            desk.toggle_lab(lab);
            assert_eq!(desk.predictive_echo, Some(expected), "{source}");
            assert_eq!(desk.lab_on(lab), expected, "{source}");
        }
    }
}
