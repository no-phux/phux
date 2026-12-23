use super::{Client, Desk, ResourceId};

impl Desk {
    fn closes_shown_or_wanted(&self, closed: &[ResourceId]) -> bool {
        self.shown_resource()
            .is_some_and(|shown| closed.contains(shown))
            || (self.connection.shown.is_none()
                && self
                    .connection
                    .wanted
                    .as_ref()
                    .is_some_and(|(wanted, _)| closed.contains(wanted)))
    }

    fn cancel_closed_wanted(&mut self, closed: &[ResourceId]) -> bool {
        self.connection
            .wanted
            .take_if(|(wanted, _)| closed.contains(wanted))
            .is_some()
    }

    pub(super) fn resource_closed(
        &mut self,
        client: &Client,
        id: &ResourceId,
        exit: Option<i32>,
    ) -> bool {
        let producer = self.producer_ended(id, exit);
        let document = self.forget_document(client, id);
        let closed = self.closing_slots(std::slice::from_ref(id));
        self.connection
            .tabs
            .recent
            .retain(|left| !closed.contains(left));
        if self.closes_shown_or_wanted(&closed) {
            let next = self.after_closing(&closed);
            self.retire_closed_views(client, &closed);
            self.close_shown(client, &closed);
            self.drop_closed_slots(&closed);
            if let Some(next) = next {
                self.want_automatic(next);
            }
            return true;
        }
        self.drop_closed_slots(&closed);
        let other = self.retire_closed_views(client, &closed);
        let cancelled = self.cancel_closed_wanted(&closed);
        producer || document || other || cancelled
    }
}
