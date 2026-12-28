/// How large a PNG or a JPEG is.
pub(super) fn measure(picture: &[u8]) -> Option<(u32, u32)> {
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
