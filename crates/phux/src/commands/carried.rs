//! What this executable carries in a marked place, so that it can be replaced
//! after the build: `crates/phux/build.rs` lays it out, and
//! `tools/src/blood/carried.ts` takes it out and puts another in.

/// The content of one place. Another content has another `id`.
pub(super) struct Carried {
    pub(super) id: u64,
    pub(super) bytes: &'static [u8],
}

impl Carried {
    /// Read a place: its mark, then the id, the length and the room, then the
    /// content. Hand it over through `std::hint::black_box`: the compiler must
    /// not know what is in it.
    pub(super) fn read(carried: &'static [u8]) -> Option<Self> {
        let (numbers, place) = carried.get(32..)?.split_at_checked(24)?;
        let mut numbers = numbers
            .as_chunks::<8>()
            .0
            .iter()
            .map(|number| u64::from_le_bytes(*number));
        let id = numbers.next()?;
        let bytes = place.get(..usize::try_from(numbers.next()?).ok()?)?;
        (!bytes.is_empty()).then_some(Self { id, bytes })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_carried_ends_where_its_place_begins_to_be_empty() {
        let of = |length: u64| {
            let mut carried = vec![b'-'; 32];
            for number in [7, length, 5] {
                carried.extend(number.to_le_bytes());
            }
            carried.extend(b"run\0\0");
            Carried::read(carried.leak()).map(|it| (it.id, it.bytes))
        };
        assert_eq!(of(3), Some((7, &b"run"[..])));
        assert_eq!(of(0), None);
        assert_eq!(of(6), None);
        assert_eq!(of(u64::MAX), None);
        assert!(Carried::read(&[0; 40]).is_none());
    }
}
