//! The 2.0 edge: what stands between protocol 2 and [`phux_core::block`].
//!
//! Unfinished, compiled only with the `line2` feature, and reached only by the
//! unfinished 2.0 server (`server2`). There is no connection here: these
//! functions turn what a client asked into what core takes, and what core did
//! into what a client is told.
//!
//! # Before anything serves this
//!
//! Nothing may answer a client from here unless these pass
//! (`crates/phux-server/tests/edge2`). What a viewer can't see does not
//! exist for it, in all it reads, is told, asks and is answered.
//!
//! | What must hold | Test |
//! | --- | --- |
//! | A view with its events is what a new read gives, and neither has the key or the name of a hidden block. | `view_plus_events_equals_a_fresh_view` |
//! | A request that names something hidden does nothing, and is answered like one that names something that was never there. No other answer names what is hidden. | `what_a_sender_can_not_see_does_not_exist_for_it`, `a_refusal_names_nothing_its_reader_can_not_see` |
//! | That holds for every place in a request where a key, a creator's id or a session's name can be, found from the types. | `every_place_in_a_request_treats_hidden_as_absent` |
//! | Only its creator, or someone who sees everything, opens a block by its creator's id. Only a host link chooses a key. | `an_id_of_a_creator_finds_nothing_for_others`, `only_a_host_link_chooses_a_key` |
//! | A request is checked and carried out in one step. | The only way in is `Asked::carry_out`. |
//! | A block that asks knows of itself, whatever is hidden from it. | `a_block_that_asks_knows_of_itself` |
//! | An event that shows a viewer nothing does not say which request caused it. | `what_shows_a_listener_nothing_names_no_request` |
//! | Looking for a session by name does not find a hidden one. | `a_hidden_session_is_not_found_by_its_name` |
//! | A request that was carried out is never answered as if nothing happened. | `a_retry_never_hears_that_nothing_happened` |
//! | An answer given again has the run the request started. Until core's receipt keeps that, it has none. | `a_request_is_carried_out_once_and_answered_twice` |
//!
//! What a server must do that no message shape can show is in
//! [`phux_protocol::v2::rules`], with the name of the test for each.

mod answer;
mod convert;
mod events;
mod given;
mod host;
mod live;
mod named;
mod news;
mod now;
mod resolve;
mod seen;
mod view;

pub use answer::{No, applied};
pub use convert::Mismatch;
pub use events::{Commit, Sent};
pub use given::{Asked, Ground, NotDone, Unfit};
pub use live::{Followed, Live, MAX_REMEMBERED};
pub use news::News;
pub use resolve::{Asker, Meant, resolve};
pub use seen::Viewer;
pub use view::{Moment, OneSession};
