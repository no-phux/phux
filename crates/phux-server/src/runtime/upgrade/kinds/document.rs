//! Carrying document resources across a graceful upgrade (ADR-0032): same
//! wire id, same record, the newest document and control class, and no
//! producer until one publishes to it again. Each document app carries its
//! own kind; the three share the blob's `documents`.
