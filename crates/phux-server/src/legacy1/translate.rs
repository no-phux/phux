//! Asks the model for what a 1.x request did, in the model's own requests.
//!
//! One 1.x request may take several. They run on a copy, so it stays all or
//! nothing. Keys, and what a layout became, come from the 1.x records.

mod leave;
