//! Line heights: Word's line spacing rules expressed as Typst text edges.
//!
//! Word lines are as tall as the font's ascent, descent and line gap
//! (single spacing), a multiple of that, or an exact height. Typst lines are
//! as tall as the text edges plus leading. Setting `leading: 0pt` and the
//! edges to Word's line box reproduces Word's line pitch and baselines.

use crate::import::ir::LineSpacing;

use super::syntax::{em, pt};

/// Vertical font metrics in em: `descent` is positive.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineMetrics {
    pub ascent: f64,
    pub descent: f64,
    pub gap: f64,
}

/// Times New Roman's metrics, used when a font is unknown.
pub const FALLBACK: LineMetrics = LineMetrics { ascent: 0.891, descent: 0.216, gap: 0.042 };

/// Looks up font metrics by family name.
pub trait FontMetrics {
    fn line(&self, family: &str) -> Option<LineMetrics>;
    /// The advance width of `text` in em, if the font is available.
    fn width(&self, family: &str, bold: bool, italic: bool, text: &str) -> Option<f64>;
}

/// Metrics without any font files: always the fallback.
pub struct NoFonts;

impl FontMetrics for NoFonts {
    fn line(&self, _: &str) -> Option<LineMetrics> {
        None
    }

    fn width(&self, _: &str, _: bool, _: bool, _: &str) -> Option<f64> {
        None
    }
}

/// Fraction of an exact line height above the baseline (measured with
/// LibreOffice, see `convert::flow::BASELINE_RATIO`).
const EXACT_BASELINE: f64 = crate::convert::flow::BASELINE_RATIO;

/// Typst text edges for a line: top (above the baseline) and bottom
/// (negative, below). Relative spacing is expressed in em so it scales with
/// the text size; exact spacing is absolute.
#[derive(Debug, Clone, PartialEq)]
pub struct Edges {
    pub top: String,
    pub bottom: String,
    /// The line height at the paragraph's size, in points.
    pub height: f64,
}

pub fn edges(line: LineSpacing, m: LineMetrics, size: f64) -> Edges {
    let natural = m.ascent + m.descent + m.gap;
    match line {
        LineSpacing::Exact(height) => exact(height),
        LineSpacing::AtLeast(height) if height > natural * size => {
            // The extra space goes above the text.
            let top = height - (m.descent + m.gap) * size;
            Edges { top: pt(top), bottom: pt(top - height), height }
        }
        LineSpacing::AtLeast(_) => relative(1.0, m),
        LineSpacing::Auto(factor) => relative(factor, m),
    }
    .with_height(size)
}

fn exact(height: f64) -> Edges {
    let top = EXACT_BASELINE * height;
    Edges { top: pt(top), bottom: pt(top - height), height }
}

/// A multiple of the natural line height. The baseline sits one ascent
/// below the line top; the line gap and any extra space go below the text
/// (measured with LibreOffice for Times New Roman and Calibri).
fn relative(factor: f64, m: LineMetrics) -> Edges {
    let natural = m.ascent + m.descent + m.gap;
    let top = m.ascent;
    let height = natural * factor;
    // Height in em; scaled by `with_height`.
    Edges { top: em(top), bottom: em(top - height), height: -height }
}

impl Edges {
    /// Resolves an em height (stored negated) at `size`.
    fn with_height(mut self, size: f64) -> Self {
        if self.height < 0.0 {
            self.height = -self.height * size;
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_lines_put_the_baseline_at_four_fifths() {
        let e = edges(LineSpacing::Exact(24.0), FALLBACK, 12.0);
        assert_eq!((e.top.as_str(), e.bottom.as_str(), e.height), ("19.2pt", "-4.8pt", 24.0));
    }

    #[test]
    fn double_spacing_doubles_the_natural_height() {
        let e = edges(LineSpacing::Auto(2.0), FALLBACK, 12.0);
        assert!((e.height - 2.0 * 1.149 * 12.0).abs() < 1e-9);
    }
}
