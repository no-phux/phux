//! A screen's pixels as a picture that phux takes.

use std::fs::File;
use std::io::{Error, Result};
use std::os::unix::fs::FileExt as _;

use phux_tile::LARGEST;
use png::{BitDepth, ColorType, Compression, Encoder, Filter};

/// What one shot of a screen is, in a file that is shared with sway.
#[derive(Debug)]
pub(crate) struct Shot {
    pub(crate) pixels: File,
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// Bytes from one row to the next.
    pub(crate) stride: u32,
    /// Red comes before blue.
    pub(crate) is_red_first: bool,
    /// The last row comes first.
    pub(crate) is_flipped: bool,
}

impl Shot {
    /// The picture in each of `formats`, of which there is only PNG here.
    pub(crate) fn files(&self, formats: &[&str], every: u32) -> Result<(u32, Vec<Vec<u8>>)> {
        let (every, png) = self.png(every)?;
        Ok((every, vec![png; formats.len()]))
    }

    /// As PNG, with one pixel of `every` so many in both directions, or of more:
    /// one that phux would not take is made smaller. It says of how many.
    fn png(&self, mut every: u32) -> Result<(u32, Vec<u8>)> {
        let size = usize::try_from(u64::from(self.stride) * u64::from(self.height));
        let mut pixels = vec![0; size.map_err(Error::other)?];
        self.pixels.read_exact_at(&mut pixels, 0)?;
        loop {
            let png = self.every(&pixels, every as usize)?;
            if png.len() <= LARGEST {
                return Ok((every, png));
            }
            every *= 2;
        }
    }

    /// One pixel of so many, in both directions.
    fn every(&self, pixels: &[u8], every: usize) -> Result<Vec<u8>> {
        let (width, height) = (self.width as usize, self.height as usize);
        let stride = self.stride as usize;
        let mut all = Vec::with_capacity(width.div_ceil(every) * height.div_ceil(every) * 3);
        for row in (0..height).step_by(every) {
            let row = if self.is_flipped {
                height - 1 - row
            } else {
                row
            };
            let row = &pixels[row * stride..][..width * 4];
            for pixel in row.chunks_exact(4 * every).chain(last(row, every)) {
                let [a, b, c, _] = [pixel[0], pixel[1], pixel[2], pixel[3]];
                all.extend(if self.is_red_first {
                    [a, b, c]
                } else {
                    [c, b, a]
                });
            }
        }
        let side = |pixels: usize| u32::try_from(pixels.div_ceil(every)).map_err(Error::other);
        let mut png = Vec::new();
        let mut encoder = Encoder::new(&mut png, side(width)?, side(height)?);
        encoder.set_color(ColorType::Rgb);
        encoder.set_depth(BitDepth::Eight);
        encoder.set_compression(Compression::Fast);
        encoder.set_filter(Filter::Up);
        encoder.write_header()?.write_image_data(&all)?;
        Ok(png)
    }
}

/// What is left of a row that does not divide.
fn last(row: &[u8], every: usize) -> Option<&[u8]> {
    let rest = row.chunks_exact(4 * every).remainder();
    (!rest.is_empty()).then_some(rest)
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    fn shot(width: u32, height: u32, pixels: &[u8]) -> Result<Shot> {
        let mut file = tempfile::tempfile()?;
        file.write_all(pixels)?;
        Ok(Shot {
            pixels: file,
            width,
            height,
            stride: width * 4,
            is_red_first: false,
            is_flipped: false,
        })
    }

    fn read(png: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
        let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info()?;
        let mut pixels = vec![0; reader.output_buffer_size().unwrap_or(0)];
        let info = reader.next_frame(&mut pixels)?;
        Ok((info.width, info.height, pixels))
    }

    #[test]
    fn colours_and_rows_are_where_they_were() -> Result<()> {
        let two = [3, 2, 1, 0, 6, 5, 4, 0];
        let mut shot = shot(1, 2, &two)?;
        assert_eq!(read(&shot.png(1)?.1)?, (1, 2, vec![1, 2, 3, 4, 5, 6]));
        shot.is_flipped = true;
        shot.is_red_first = true;
        assert_eq!(read(&shot.png(1)?.1)?, (1, 2, vec![6, 5, 4, 3, 2, 1]));
        Ok(())
    }

    #[test]
    fn a_picture_that_is_too_large_becomes_smaller() -> Result<()> {
        // Nothing makes noise smaller.
        let mut last = 1_u32;
        let noise: Vec<u8> = std::iter::repeat_with(|| {
            last ^= last << 13;
            last ^= last >> 17;
            last ^= last << 5;
            last.to_le_bytes()
        })
        .take(1601 * 1201)
        .flatten()
        .collect();
        let (every, png) = shot(1601, 1201, &noise)?.png(1)?;
        assert!(png.len() <= LARGEST);
        assert_eq!(every, 2);
        let (width, height, _) = read(&png)?;
        assert_eq!((width, height), (801, 601));
        Ok(())
    }
}
