//! `SEND_DOCUMENT_INPUT`: relay a viewer's typed intent to the document's
//! producer (`docs/resource-kinds.md#producers`). A copy is held until the
//! producer answers so only the asking viewer gets the text; a paste is held
//! briefly so a failed one says so.
