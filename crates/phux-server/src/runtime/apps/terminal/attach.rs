//! `ATTACH`, `SPAWN_RESOURCE`, and `MOVE_RESOURCE` handling, plus the per-pane
//! output pumps that publish bootstrap generations and live output.

#[cfg(test)]
use crate::runtime::prepare_attach;

mod bootstrap;
mod bootstrap_queue;
mod handle;
mod output_pump;
mod output_pump_gap;
mod output_pump_resync;
mod output_pump_screens;
mod pane_capture;
mod prepare;
mod publication;
mod pump_loop;
mod target;

#[cfg(test)]
use bootstrap_queue::GAP_RESYNC_QUEUE_WAIT;
#[cfg(test)]
use publication::release_gates;
#[cfg(test)]
use pump_loop::next_wait;

#[cfg(test)]
mod tests;
