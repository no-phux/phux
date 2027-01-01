use std::num::NonZeroU16;

/// A `COLSxROWS` geometry, both axes [`NonZeroU16`]. `x` and `X` are both
/// accepted as the separator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Geometry {
    pub(crate) cols: NonZeroU16,
    pub(crate) rows: NonZeroU16,
}

/// Parse `COLSxROWS`, naming the offending half in diagnostics.
impl std::str::FromStr for Geometry {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        parse_geometry(value)
    }
}

pub(crate) fn parse_geometry(value: &str) -> Result<Geometry, String> {
    let (cols, rows) = value
        .split_once(['x', 'X'])
        .ok_or_else(|| format!("expected COLSxROWS (e.g. 120x40), got '{value}'"))?;
    Ok(Geometry {
        cols: parse_axis(cols, "cols")?,
        rows: parse_axis(rows, "rows")?,
    })
}

/// Parse one axis of a geometry, rejecting zero with the reason rather than
/// a bare range error: a zero-dimension grid is not a small grid, it is a
/// grid libghostty refuses to build.
fn parse_axis(value: &str, axis: &str) -> Result<NonZeroU16, String> {
    let parsed: u16 = value
        .parse()
        .map_err(|_| format!("{axis} must be a whole number of cells, got '{value}'"))?;
    NonZeroU16::new(parsed)
        .ok_or_else(|| format!("{axis} must be at least 1; a 0-cell grid does not exist"))
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn parses_a_well_formed_geometry() {
        let geom = parse_geometry("120x40").expect("120x40 parses");
        assert_eq!(geom.cols.get(), 120);
        assert_eq!(geom.rows.get(), 40);
        assert_eq!(parse_geometry("120X40").expect("uppercase X parses"), geom);
    }

    /// Each malformed spelling fails with a diagnostic naming its fix; a zero
    /// axis never reaches libghostty, which would silently clamp it.
    #[test]
    fn rejects_malformed_geometry() {
        for (spec, hint) in [
            ("12040", "COLSxROWS"),
            ("0x40", "at least 1"),
            ("120x0", "at least 1"),
            ("wide x tall", "whole number"),
        ] {
            let err = parse_geometry(spec).expect_err(spec);
            assert!(err.contains(hint), "{spec}: unhelpful diagnostic: {err}");
        }
    }
}
