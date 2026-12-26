//! `phux.agents.installed/v1`: which agents this computer has
//! (`docs/building.md#which-agents-are-installed`).

use phux_protocol::wire::frame::{INSTALLED_AGENTS_KEY, Scope};

use crate::about::agents;
use crate::state::SharedState;

/// Look again if `key` is the one that says so, unless that is being done.
/// What is found goes to the subscribers of the key when it is another list.
pub(super) fn look_if_asked(state: &SharedState, scope: &Scope, key: &str) {
    if !matches!(scope, Scope::Global) || key != INSTALLED_AGENTS_KEY || !agents::is_idle() {
        return;
    }
    let (shell, login) = state.with(|s| (s.config().shell.clone(), s.config().login_shell));
    let state = state.clone();
    tokio::task::spawn_local(async move {
        let found = agents::installed(&shell, login).await;
        if let Some(json) = found.and_then(|found| serde_json::to_vec(&found).ok()) {
            state.with_mut(|s| s.metadata_set(&Scope::Global, INSTALLED_AGENTS_KEY, json));
        }
    });
}
