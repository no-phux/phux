//! Named numeric conversions, so lossy casts are visible and uniform.
//!
//! The `sat_*` conversions keep Rust's float-to-integer `as` semantics on
//! purpose: they truncate toward zero and saturate at the target's bounds,
//! with NaN as 0. A negative pixel offset becomes cell 0, a huge one the
//! last representable index. Callers that mean to round call `floor`,
//! `round` or `ceil` first. Every `f32` widens to `f64` exactly, so taking
//! either gives the same answer as casting the `f32` itself.

macro_rules! saturating {
    ($($name:ident -> $to:ty;)*) => {$(
        #[doc = concat!("`v as ", stringify!($to), "`: truncates toward zero, saturates, NaN is 0.")]
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "saturating `as` is this function's contract"
        )]
        pub(crate) fn $name(v: impl Into<f64>) -> $to {
            v.into() as $to
        }
    )*};
}

saturating! {
    sat_u64 -> u64;
    sat_u32 -> u32;
    sat_u16 -> u16;
    sat_u8 -> u8;
    sat_i64 -> i64;
    sat_i32 -> i32;
}

#[cfg(test)]
saturating! {
    sat_usize -> usize;
}

/// The nearest `f32` to `v`: seconds and coordinates computed in `f64`
/// handed to `f32` geometry, where the lost precision is below a pixel.
#[expect(
    clippy::cast_possible_truncation,
    reason = "rounding to f32 is the point"
)]
pub(crate) const fn narrow(v: f64) -> f32 {
    v as f32
}

/// `bytes` as lowercase hex, two digits each.
pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
}

/// `step` along from `at` in a list of `len`, wrapping; 0 in an empty list.
pub(crate) const fn stepped(at: usize, step: isize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    let (at, by) = (at % len, step.unsigned_abs() % len);
    if step < 0 {
        (at + len - by) % len
    } else {
        (at + by) % len
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the `as` casts are the reference"
    )]
    fn saturating_conversions_match_as_casts() {
        for v in [
            -3.7_f32,
            -0.0,
            0.0,
            0.49,
            0.5,
            1.99,
            255.5,
            70_000.0,
            1e12,
            f32::INFINITY,
            f32::NAN,
        ] {
            assert_eq!(sat_usize(v), v as usize, "{v}");
            assert_eq!(sat_u32(v), v as u32, "{v}");
            assert_eq!(sat_u16(v), v as u16, "{v}");
            assert_eq!(sat_u8(v), v as u8, "{v}");
            assert_eq!(sat_i32(v), v as i32, "{v}");
            assert_eq!(sat_i64(v), v as i64, "{v}");
        }
        assert_eq!(sat_usize(-1.0_f64), 0);
        assert_eq!(sat_u8(300.0_f64), 255);
        assert_eq!(narrow(0.1).to_bits(), 0.1_f32.to_bits());
    }

    #[test]
    fn hex_is_two_lowercase_digits_a_byte() {
        assert_eq!(hex(&[0x00, 0x0f, 0xab]), "000fab");
        assert_eq!(hex(&[]), "");
    }

    #[test]
    fn stepping_wraps_both_ways() {
        assert_eq!(stepped(0, -1, 3), 2);
        assert_eq!(stepped(2, 1, 3), 0);
        assert_eq!(stepped(1, -7, 3), 0);
        assert_eq!(stepped(1, 7, 3), 2);
        assert_eq!(stepped(0, 1, 0), 0);
    }
}
