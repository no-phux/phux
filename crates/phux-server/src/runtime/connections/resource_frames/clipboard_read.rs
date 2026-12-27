//! `CLIPBOARD_REPLY`: a client answers a pane's OSC 52 clipboard read
//! (`docs/program-sequences.md#clipboard-osc-52`). Host admission already
//! required input authority on the pane (subscribed, not a viewer, not
//! blocked by another client's lease, not exited); this adds the selection
//! rule and the audit record, which names the pane and the size, never the
//! text.
