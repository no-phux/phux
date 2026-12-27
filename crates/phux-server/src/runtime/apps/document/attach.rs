//! Bootstrapping a viewer onto a document resource: the newest document
//! as one cut, then every later document live. A viewer that falls behind
//! is fenced and recut from the newest document: it skips intermediate
//! documents, never silently.
