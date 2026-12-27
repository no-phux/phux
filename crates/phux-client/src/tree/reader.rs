//! Folds one document resource's frames into documents through the
//! kernel's document lane, so a headless snapshot or follow keeps the same
//! rails as an attached client: exact generation identity, contiguous
//! chunks, bounded staging, tombstones, and forward-only live frames.

#[cfg(test)]
mod tests;
