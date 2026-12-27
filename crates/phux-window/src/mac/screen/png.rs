/// The width and height that a PNG says it has.
pub(super) fn size_of(png: &[u8]) -> Option<(u32, u32)> {
    let side = |at: usize| Some(u32::from_be_bytes(png.get(at..at + 4)?.try_into().ok()?));
    png.starts_with(b"\x89PNG").then_some(())?;
    Some((side(16)?, side(20)?))
}

#[cfg(test)]
mod tests {
    use super::size_of;

    #[test]
    fn a_picture_says_how_large_it_is() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend([0, 0, 5, 0, 0, 0, 3, 32]);
        assert_eq!(size_of(&png), Some((1280, 800)));
        assert_eq!(size_of(b"\x89PNG"), None);
        assert_eq!(size_of(&[0; 40]), None);
    }
}
