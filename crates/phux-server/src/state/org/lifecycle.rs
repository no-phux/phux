//! Retry executor evidence and intended retirement, never execution or teardown.
//! One entry per extant execution or dormant record bounds retained work.
//! Undurable evidence and retirement intent can still be lost on a hard crash.

#[cfg(test)]
mod tests;
