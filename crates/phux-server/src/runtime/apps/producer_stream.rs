//! The stream mechanics a producer-fed kind shares: one ordered attach
//! transaction (subscribe, cut, retire the prior generation, publish
//! BEGIN/chunks/READY, run the live pump), the live pump itself, and the
//! spawn registration every producer child goes through.
//!
//! This module names no engine. Each kind brings its cut (how it chunks a
//! payload and which profile it announces), its lag recovery, and its
//! client-visible refusals; everything here is what those kinds would
//! otherwise each write out the same way.
