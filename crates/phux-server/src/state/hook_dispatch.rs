use super::ServerState;

impl ServerState {
    /// Install the event-hook dispatcher handle (phux-r82.1). Called once
    /// at server startup, after [`crate::hooks::spawn_hook_dispatcher`].
    pub(crate) fn set_hook_dispatcher(&mut self, dispatcher: crate::hooks::HookDispatcher) {
        self.hook_dispatcher = Some(dispatcher);
    }

    /// The installed event-hook dispatcher handle, if any. `None` means no
    /// hooks are configured and firing events is a no-op.
    #[must_use]
    pub(crate) const fn hook_dispatcher(&self) -> Option<&crate::hooks::HookDispatcher> {
        self.hook_dispatcher.as_ref()
    }
}

impl super::SharedState {
    /// Fire `event`, if there is a dispatcher. Takes the state lock briefly,
    /// so never call it inside `with`/`with_mut`.
    pub(crate) fn fire_hook(&self, event: crate::hooks::HookEvent) {
        let Some(dispatcher) = self.with(|s| s.hook_dispatcher().cloned()) else {
            return;
        };
        dispatcher.fire(event);
    }
}
