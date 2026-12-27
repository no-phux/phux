//! Screen mode (`HELLO.LAG_SCREENS`). While a client lags behind a flood, its
//! native stream becomes a state-sync generation: the pane's actor sends it row
//! diffs paced by its acks, and this pump forwards no raw output. Once the pane
//! is quiet, a native generation replaces it.
