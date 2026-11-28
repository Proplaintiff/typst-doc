//! Page geometry.

use typst::foundations::{Resolve, StyleChain};
use typst::introspection::TagElem;
use typst::layout::{Abs, Length, PageElem, Paper, Rel, Size};
use typst::routines::Pair;
use typst_layout::PagedDocument;

use super::flow;
use crate::model::{Block, Section, Sides};

/// Resolved page size and margins, in points.
#[derive(Debug, Clone, Copy)]
pub struct Geometry {
    pub width: f64,
    pub height: f64,
    pub margin: Sides,
}

impl Geometry {
    pub fn content_width(&self) -> f64 {
        self.width - self.margin.left - self.margin.right
    }

    /// Builds the Word section. `shift` (≤ 0) moves the top margin up so
    /// that lines whose Word box starts above their Typst box still line up
    /// at the top of every page; `first_space` (≥ 0) is extra space before
    /// the first block.
    pub fn section(&self, shift: f64, first_space: f64, body: &mut Vec<Block>) -> Section {
        let mut margin = self.margin;
        margin.top = (margin.top + shift).max(flow::MIN_SPACER);
        if first_space > flow::MIN_SPACER {
            match body.first() {
                Some(Block::Paragraph(_)) => flow::set_space_before(body, first_space),
                _ => body.insert(0, flow::spacer(first_space)),
            }
        }
        Section {
            page_width: self.width,
            page_height: self.height,
            margin,
            header_distance: 0.0,
            footer_distance: 0.0,
            furniture: Vec::new(),
            first_page_furniture: None,
        }
    }
}

/// Resolves the page geometry like `typst-layout` does for the first page run.
pub fn geometry(pairs: &[Pair], styles: StyleChain, paged: &PagedDocument) -> Geometry {
    // Page set rules at the top of the document are in effect for the first
    // non-tag element.
    let styles = pairs
        .iter()
        .find(|(content, _)| !content.is::<TagElem>())
        .map_or(styles, |&(_, styles)| styles);

    // Prefer the laid-out size: it accounts for `flipped` and auto sizes.
    let size = paged.pages().first().map(|page| page.frame.size()).unwrap_or_else(|| {
        Size::new(
            styles.resolve(PageElem::width).unwrap_or(Paper::A4.width()),
            styles.resolve(PageElem::height).unwrap_or(Paper::A4.height()),
        )
    });
    let min = size.x.min(size.y);
    let default = Rel::<Length>::from((2.5 / 21.0) * min);
    let margin = styles
        .get(PageElem::margin)
        .unwrap_or_default()
        .sides
        .map(|side| side.and_then(typst::foundations::Smart::custom).unwrap_or(default))
        .resolve(styles)
        .relative_to(size);

    let pt = |abs: Abs| abs.to_pt();
    Geometry {
        width: pt(size.x),
        height: pt(size.y),
        margin: Sides {
            top: pt(margin.top),
            right: pt(margin.right),
            bottom: pt(margin.bottom),
            left: pt(margin.left),
        },
    }
}
