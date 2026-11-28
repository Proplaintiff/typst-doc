//! Text styling: Typst text styles to Word run properties, and the font
//! metrics needed to reproduce Typst's line geometry.

use comemo::Tracked;
use typst::World;
use typst::foundations::StyleChain;
use typst::layout::Abs;
use typst::text::{
    DecoLine, Font, FontStyle, FontVariant, FontWeight, TextEdgeBounds, TextElem, families,
    variant,
};
use typst::visualize::Paint;

use crate::model::{Rgb, RunProps};

/// Converts the text styles in effect into Word run properties.
pub fn run_props(styles: StyleChain) -> RunProps {
    let variant = variant(styles);
    let mut props = RunProps {
        font: families(styles).next().map(|family| family.as_str().to_string()),
        size: Some(styles.resolve(TextElem::size).to_pt()),
        bold: variant.weight >= FontWeight::SEMIBOLD,
        italic: variant.style != FontStyle::Normal,
        color: paint_rgb(styles.get_ref(TextElem::fill)).filter(|c| *c != Rgb::BLACK),
        ..Default::default()
    };
    for deco in styles.get_cloned(TextElem::deco).iter() {
        match deco.line {
            DecoLine::Underline { .. } => props.underline = true,
            DecoLine::Strikethrough { .. } => props.strike = true,
            _ => {}
        }
    }
    props
}

/// Run properties for text drawn from a laid-out frame.
pub fn frame_run_props(font: &Font, size: Abs, fill: &Paint) -> RunProps {
    let info = font.info();
    RunProps {
        font: Some(info.family.clone()),
        size: Some(size.to_pt()),
        bold: info.variant.weight >= FontWeight::SEMIBOLD,
        italic: info.variant.style != FontStyle::Normal,
        color: paint_rgb(fill).filter(|c| *c != Rgb::BLACK),
        ..Default::default()
    }
}

/// Extracts a solid color, if the paint is one.
pub fn paint_rgb(paint: &Paint) -> Option<Rgb> {
    match paint {
        Paint::Solid(color) => {
            let [r, g, b, _] = color.to_vec4_u8();
            Some(Rgb(r, g, b))
        }
        _ => None,
    }
}

/// Vertical metrics of a line of text in the current style.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineMetrics {
    /// Distance from the line top to the baseline.
    pub top_edge: f64,
    /// Distance from the baseline to the line bottom.
    pub bottom_edge: f64,
    /// Width of a space character.
    pub space: f64,
}

impl LineMetrics {
    pub fn height(&self) -> f64 {
        self.top_edge + self.bottom_edge
    }
}

/// Computes the line metrics Typst uses for text in `styles`.
pub fn line_metrics(world: Tracked<dyn World + '_>, styles: StyleChain) -> LineMetrics {
    let size = styles.resolve(TextElem::size);
    let fallback = LineMetrics {
        top_edge: 0.75 * size.to_pt(),
        bottom_edge: 0.25 * size.to_pt(),
        space: 0.25 * size.to_pt(),
    };
    let Some(font) = select_font(world, styles) else { return fallback };
    let instance = font.instantiate(variant(styles), size, &Default::default());
    let (top, bottom) = instance.edges(
        styles.get(TextElem::top_edge),
        styles.get(TextElem::bottom_edge),
        size,
        TextEdgeBounds::Zero,
    );
    let space = instance
        .ttf()
        .glyph_index(' ')
        .and_then(|glyph| instance.x_advance(glyph.0))
        .map(|em: typst::layout::Em| em.at(size).to_pt())
        .unwrap_or(fallback.space);
    LineMetrics { top_edge: top.to_pt(), bottom_edge: bottom.to_pt(), space }
}

/// Selects the first available font of the style's family list.
fn select_font(world: Tracked<dyn World + '_>, styles: StyleChain) -> Option<Font> {
    let variant: FontVariant = variant(styles);
    let book = world.book();
    families(styles)
        .find_map(|family| book.select(family.as_str(), variant))
        .and_then(|index| world.font(index))
}

/// Approximate advance width of `text` in the style's font (no kerning).
pub fn text_width(world: Tracked<dyn World + '_>, styles: StyleChain, text: &str) -> f64 {
    let size = styles.resolve(TextElem::size);
    let Some(font) = select_font(world, styles) else {
        return 0.5 * size.to_pt() * text.chars().count() as f64;
    };
    let instance = font.instantiate(variant(styles), size, &Default::default());
    text.chars()
        .map(|c| {
            instance
                .ttf()
                .glyph_index(c)
                .and_then(|glyph| instance.x_advance(glyph.0))
                .map(|em: typst::layout::Em| em.at(size).to_pt())
                .unwrap_or(0.5 * size.to_pt())
        })
        .sum()
}
