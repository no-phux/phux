//! State an app keeps in [`ServerState`] without the host knowing its type.
//!
//! Each app owns its slot types and reaches them through
//! [`ServerState::app_slot`] and [`ServerState::app_slot_mut`]; the host
//! holds them by [`TypeId`] and only tells each one when a resource is
//! reaped.

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Default)]
    struct Counts(Vec<ResourceId>);

    impl AppSlot for Counts {
        fn forget_resource(&mut self, resource: ResourceId, _wire: Option<&WireResourceId>) {
            self.0.retain(|kept| *kept != resource);
        }
    }

    #[test]
    fn a_slot_is_empty_until_written_and_forgets_reaped_resources() {
        let mut state = ServerState::new();
        assert!(state.app_slot::<Counts>().is_none());
        let resource = ResourceId::default();
        state.app_slot_mut::<Counts>().0.push(resource);
        assert_eq!(state.app_slot::<Counts>().map(|c| c.0.len()), Some(1));
        state.app_slots.forget_resource(resource, None);
        assert_eq!(state.app_slot::<Counts>().map(|c| c.0.len()), Some(0));
    }
}
