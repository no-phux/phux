//! Journal cursors (ADR-0123): `server_id_hex:seq`, the position a resumable
//! observer reached.
//!
//! Only the issuing server incarnation honors one; a void
//! cursor falls back to the level read, which a cursor never
//! replaces.

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cursor_round_trips_through_its_printed_form() {
        let cursor = Cursor::new(vec![0x00, 0xab, 0x10], 42).unwrap();
        assert_eq!(cursor.to_string(), "00ab10:42");
        assert_eq!("00ab10:42".parse::<Cursor>().unwrap(), cursor);
    }

    #[test]
    fn malformed_cursors_are_refused() {
        for bad in ["", "abc", ":4", "zz:1", "abc:1", "ab:", "ab:-1", "ab:x"] {
            assert!(bad.parse::<Cursor>().is_err(), "{bad:?} parsed");
        }
        assert!(Cursor::new(Vec::new(), 1).is_none());
    }
}
