//! Captured, pollable legacy actions; process/env/log policy belongs to producer.
use crate::desk::{Desk, NoticeKind};
use crate::features::plugins::legacy::Job;
use phux_plugin::{PluginActionOutcome, PluginActionOutput, PluginActionRequest};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

impl Desk {
    pub(super) fn start_plugin_legacy(&mut self, request: PluginActionRequest) {
        if !self.plugin_retirement_capacity() {
            return;
        }
        let Some(catalog) = self.plugins.actions.snapshot.clone() else {
            return;
        };
        let generation = catalog.generation;
        let fence = self.extension_lifetime_fence();
        let cancel = Arc::new(AtomicBool::new(false));
        let retiring = cancel.clone();
        let log = self.plugins.actions.log.clone();
        let starting = super::worker(self.waker.clone(), move || {
            if retiring.load(Ordering::Acquire) {
                return Err("Legacy startup retired before handoff.".into());
            }
            let action = phux_plugin::start_catalog_legacy_action_blocking(&catalog, &request, log)
                .map_err(|error| error.to_string())?;
            if retiring.load(Ordering::Acquire) {
                action.cancel();
            }
            Ok(action)
        });
        match starting {
            Ok(starting) => {
                self.plugins.actions.running = Some(Job {
                    generation,
                    fence,
                    starting: Some(starting),
                    action: None,
                    cancel,
                });
            }
            Err(reason) => self.say(NoticeKind::Error, reason),
        }
    }

    pub(super) fn retire_plugin_legacy(&mut self) {
        if let Some(job) = self.plugins.actions.running.take() {
            job.cancel();
            self.plugins.actions.retired.push(job);
        }
    }

    pub(super) fn pump_plugin_legacy(&mut self) -> bool {
        let retired = self.poll_retired_legacy();
        let Some(mut job) = self.plugins.actions.running.take() else {
            return retired;
        };
        let current = self.plugins.actions.snapshot.as_ref().map(|s| s.generation)
            == Some(job.generation)
            && (job.fence)(self);
        if !current {
            job.cancel();
            self.plugins.actions.retired.push(job);
            return true;
        }
        match job.poll() {
            Ok(None) => {
                self.plugins.actions.running = Some(job);
                retired
            }
            Ok(Some(result)) => {
                self.finish_legacy_notice(result);
                true
            }
            Err(reason) => {
                self.say(NoticeKind::Error, reason);
                true
            }
        }
    }

    fn poll_retired_legacy(&mut self) -> bool {
        let mut retained = Vec::new();
        let mut changed = false;
        for mut job in std::mem::take(&mut self.plugins.actions.retired) {
            match job.poll() {
                Ok(None) => retained.push(job),
                outcome => {
                    self.plugins
                        .actions
                        .note(format!("Retired legacy cleanup settled: {outcome:?}"));
                    changed = true;
                }
            }
        }
        self.plugins.actions.retired = retained;
        changed
    }

    fn finish_legacy_notice(&mut self, result: Result<PluginActionOutput, String>) {
        match result.and_then(|output| legacy_success(&output)) {
            Ok(()) => self.say(NoticeKind::Info, "Plugin action completed."),
            Err(reason) => self.say(NoticeKind::Error, reason),
        }
    }
}

fn legacy_success(output: &PluginActionOutput) -> Result<(), String> {
    match (output.outcome, output.exit_code) {
        (PluginActionOutcome::Completed, Some(0)) => Ok(()),
        (PluginActionOutcome::Completed, Some(code)) => Err(format!(
            "Plugin action exited with status {code}. See phux plugin log."
        )),
        (PluginActionOutcome::Completed, None) => {
            Err("Plugin action terminated by a signal. See phux plugin log.".into())
        }
        (PluginActionOutcome::TimedOut, _) => {
            Err("Plugin action timed out. See phux plugin log.".into())
        }
    }
}
