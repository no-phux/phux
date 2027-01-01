//! What agents say of themselves, for whichever kind of resource runs one.
//!
//! [`session`] checks and keeps the records of an agent's conversation.
//! [`state`] ranks the sources of what an agent does, [`asked`] is a question.
//! [`parent`] is how those reports reach the resource an agent runs in, so the
//! host need not name that resource's engine.

pub mod asked;
pub mod parent;
pub mod session;
pub mod state;
