//! Unit conversions between typographic points and the units OOXML uses.
//!
//! All geometry in the intermediate model is stored in points (`f64`). The
//! writer converts at the edge using the helpers here.

/// Twentieths of a point ("twips"): page sizes, margins, spacing, indents.
pub fn twips(pt: f64) -> i64 {
    (pt * 20.0).round() as i64
}

/// English Metric Units: DrawingML positions and extents.
pub fn emu(pt: f64) -> i64 {
    (pt * 12_700.0).round() as i64
}

/// Half-points: run font sizes.
pub fn half_points(pt: f64) -> i64 {
    (pt * 2.0).round() as i64
}

/// Eighths of a point: paragraph and table border widths. Word accepts 2..=96.
pub fn eighths(pt: f64) -> i64 {
    ((pt * 8.0).round() as i64).clamp(2, 96)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_points() {
        assert_eq!(twips(12.0), 240);
        assert_eq!(twips(24.0), 480);
        assert_eq!(emu(1.0), 12_700);
        assert_eq!(emu(72.0), 914_400);
        assert_eq!(half_points(12.0), 24);
        assert_eq!(half_points(10.5), 21);
    }

    #[test]
    fn clamps_border_widths() {
        assert_eq!(eighths(0.5), 4);
        assert_eq!(eighths(0.01), 2);
        assert_eq!(eighths(100.0), 96);
    }
}
