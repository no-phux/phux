//! Pictures of a page: how large one is, and where two are not the same.

use std::cell::RefCell;

use crate::server::{SOON, until_or};

/// How large a PNG or a JPEG is.
pub fn measure(picture: &[u8]) -> Option<(u32, u32)> {
    if picture.starts_with(b"\x89PNG") {
        let side = |at: usize| {
            Some(u32::from_be_bytes(
                picture.get(at..at + 4)?.try_into().ok()?,
            ))
        };
        return Some((side(16)?, side(20)?));
    }
    let mut at = 2;
    loop {
        let part = picture.get(at..at + 9)?;
        let two = |at: usize| u32::from(part[at]) << 8 | u32::from(part[at + 1]);
        if matches!(part[1], 0xC0..=0xC2) {
            return Some((two(7), two(5)));
        }
        at += 2 + two(2) as usize;
    }
}

/// What sets two PNGs of a page apart, in a line: how many pixels, where, and
/// by how much.
fn apart(one: &[u8], other: &[u8]) -> String {
    let read = |png: &[u8]| {
        let mut reader = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .ok()?;
        let mut rows = vec![0; reader.output_buffer_size()?];
        let info = reader.next_frame(&mut rows).ok()?;
        let wide = if info.bit_depth == png::BitDepth::Sixteen {
            2
        } else {
            1
        };
        let each = info.color_type.samples() * wide;
        Some(((info.width, info.height), (info.line_size, each), rows))
    };
    let (Some((size, (row, each), one)), Some((other_size, other_shape, other))) =
        (read(one), read(other))
    else {
        return "one of them is no PNG".to_owned();
    };
    if (size, (row, each)) != (other_size, other_shape) {
        return format!("one is {size:?} and the other {other_size:?}");
    }
    let (mut count, mut most) = (0, 0);
    let (mut left, mut top, mut right, mut bottom) = (usize::MAX, usize::MAX, 0, 0);
    for (y, (one, other)) in one.chunks(row).zip(other.chunks(row)).enumerate() {
        for (x, (one, other)) in one.chunks(each).zip(other.chunks(each)).enumerate() {
            if one == other {
                continue;
            }
            count += 1;
            (left, top, right, bottom) = (left.min(x), top.min(y), right.max(x), bottom.max(y));
            let by = one
                .iter()
                .zip(other)
                .map(|(one, other)| one.abs_diff(*other));
            most = most.max(by.max().unwrap_or(0));
        }
    }
    if count == 0 {
        return format!("no pixel of {size:?} differs, only the files do");
    }
    format!(
        "{count} pixels of {size:?} differ, from {left},{top} to {right},{bottom}, by up to {most} of 255"
    )
}

/// Take two pictures until they are the same one, or say where the last two
/// were not.
pub fn until_same(what: &str, mut take: impl FnMut() -> (Vec<u8>, Vec<u8>)) -> Vec<u8> {
    let last = RefCell::new((Vec::new(), Vec::new()));
    let look = || {
        let (one, other) = take();
        let same = (one == other).then(|| one.clone());
        last.replace((one, other));
        same
    };
    until_or(SOON, look, || {
        let (one, other) = &*last.borrow();
        format!("{what}: {}", apart(one, other))
    })
}
