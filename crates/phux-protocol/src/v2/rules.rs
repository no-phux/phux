//! What no shape can show: how the protocol grows, and what a server must do.
//!
//! Each rule has the name of the test that holds a server to it. The server
//! that speaks 2.0 (`crates/phux-server/src/edge`) must have every one of
//! them before it ships.
//!
//! # Growing
//!
//! An older peer is never wrong for being older. Whoever is newer sends it
//! only what it can use.
//!
//! | Rule | Test |
//! | --- | --- |
//! | A new kind of change goes only to a client whose `HELLO.features` names it. The others get [`Change::Other`](super::Change::Other) with the same number, so no phone reads a whole session again for something it can't show. | `a_new_kind_of_change_reaches_only_who_named_it` |
//! | A field that *narrows* a request ("only if", "no more than") is sent only when `HELLO_OK.features` names it, because an older server skips it and does the wider thing. A hub asks that of the host that will act, not only of itself. | `a_narrowing_field_waits_for_the_host_that_acts` |
//! | A new value in a closed list, such as [`RunState`](super::RunState) or [`LayoutNode`](super::LayoutNode), is sent only to a client that named it. The others get the nearest value they know: they could not read the session at all otherwise. | `an_older_client_gets_the_nearest_value_it_knows` |
//! | A limit may grow. A record over the old one goes only to a peer that named the new one; for any other it is cut to fit, or refused with a reason. | `a_larger_record_goes_only_to_who_named_it` |
//! | A new answer that can come in parts has `more` from the start, because an older client would take the first part for the whole. | Nothing to run: it is a rule for whoever adds one. |
//!
//! # Events
//!
//! | Rule | Test |
//! | --- | --- |
//! | One change that takes several `EVENT`s sends them together, with `more` on all but the last. | `view_plus_events_equals_a_fresh_view` |
//! | Blocks that leave in one change have the same `at`. Their [`Change::BlockGone`](super::Change::BlockGone)s are sent in the order the server adds them to [`SessionView::left`](super::SessionView::left), so that a client keeps the same list and drops the same ones over its limit. | `blocks_that_leave_together_are_sent_in_the_order_they_are_listed` |
//! | An event nobody got is said to be missed ([`Change::Missed`](super::Change::Missed)), even when nothing else follows. | `a_dropped_last_event_is_said` |
//! | A client that comes back names the connection it had. That one is over then, and what it still brings is not taken. Nobody else can name it. | `what_a_silent_way_held_is_not_typed_once_its_phone_is_back` |
//!
//! # What a person has not seen
//!
//! | Rule | Test |
//! | --- | --- |
//! | Every device enrolled as a person's belongs to the owner, as the owner's local clients do. They share one [`Unseen`](super::Unseen) for each block: looking on one clears it on all. | `a_phone_and_a_desktop_share_what_is_unseen` |
//! | A client of an agent or a script never clears one. | `an_agent_looking_clears_nothing` |
//! | `SEEN` clears up to the time it gives, and never past the server's own now. | `seen_in_the_future_clears_only_until_now` |
//! | A hub keeps the marks for its own people. It tells another host that they looked with `SEEN`, never with `SHOWING`, which can't say who. | `a_hub_keeps_marks_for_its_own_people` |
//!
//! # What a viewer may not learn
//!
//! | Rule | Test |
//! | --- | --- |
//! | Lists and counts are of what that viewer could see: [`SessionView::left`](super::SessionView::left), and `blocks`, `needs_you` and `unseen` in a [`SessionLine`](super::SessionLine). For `left`, what counts is what it could see when the block left. | `a_guest_never_learns_of_a_block_it_could_not_see` |
//! | What a viewer can see never says which block it can't see. A link to one has [`HIDDEN_BLOCK`](super::HIDDEN_BLOCK) as its key and no name: what a block is bound to, runs in, is shown with, was opened by and acts for, and who asked for a close. When the other block is shown or hidden, the rows that name it are sent again. A refusal names none either. | `view_plus_events_equals_a_fresh_view`, `a_refusal_names_nothing_its_reader_can_not_see` |
//! | What a sender can't see does not exist for it. A request that names something hidden does nothing, and is answered in the words for something that was never there. | `what_a_sender_can_not_see_does_not_exist_for_it` |
//! | An event that is [`Change::Other`](super::Change::Other) because its viewer may not see what changed has no `operation`. | `what_shows_a_listener_nothing_names_no_request` |
//! | A request that was carried out is never answered with [`Failure::Refused`](super::server::Failure::Refused). When its result can't be told any more, that is [`Failure::Unknown`](super::server::Failure::Unknown). | `a_retry_never_hears_that_nothing_happened` |
//! | Short numbers have gaps, so a viewer can guess how many blocks it can't see. That is accepted: a number of its own for each viewer would mean another block on another screen. | Nothing to run. |
//! | A viewer from which anything is hidden hears of a change to the host's lists other than its own sessions as [`Change::Other`](super::Change::Other), and never which request made it. | `view_plus_events_equals_a_fresh_view`, `what_shows_a_listener_nothing_names_no_request` |
//! | [`LeftWhy::Moved`](super::LeftWhy::Moved) has no `to` for a viewer that can't see that session. | `a_move_hides_a_session_the_viewer_can_not_see` |
//! | When a creator says "not shared" after a block has left, its name goes from every [`Left`](super::Left) too. Whoever got that one gets [`Change::BlockGone`](super::Change::BlockGone) again, with the same block and `at` and no name. | `a_name_goes_when_not_shared_comes_late` |
