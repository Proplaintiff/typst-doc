//! Vertical flow: reproduces Typst's spacing rules and maps the resulting
//! positions onto Word's paragraph spacing model.
//!
//! Typst positions blocks with explicit spacing items. Weak spacing collapses
//! with adjacent weak spacing (the stronger / larger one wins), disappears at
//! the start of a container, and is trimmed at its end. This mirrors
//! `typst-layout`'s flow distributor.
//!
//! Each converted element records how its Word box relates to its Typst box:
//! `top` = Word top - Typst top, `bottom` = Word bottom - Typst bottom. For a
//! paragraph with exact line height `L`, Word draws the baseline at
//! `BASELINE_RATIO * L` below the line top, while Typst draws it `top_edge`
//! below. Knowing both offsets lets us compute the Word spacing that puts every
//! baseline where Typst put it.

use crate::model::{Block, Drawing, Inline, ParProps, Paragraph, RunProps};

/// Fraction of an exact-height line that renderers place above the baseline.
/// Measured with LibreOffice for several heights (24, 12, 40, 13.28pt).
pub const BASELINE_RATIO: f64 = 0.8;

/// Height of the smallest spacer paragraph Word can represent (one twip).
pub const MIN_SPACER: f64 = 0.05;

/// One item in a vertical flow.
#[derive(Debug, Clone)]
pub enum FlowItem {
    /// Spacing with Typst's weakness level (0 = strong).
    Space { amount: f64, weakness: u8 },
    /// Converted content.
    Elem(Elem),
    /// An explicit page break: weak spacing does not carry across it.
    PageBreak,
    /// Page-anchored drawings (placed content). They take no space and are
    /// attached to a paragraph on the same page.
    Anchor(Vec<Drawing>),
}

/// Converted content and the offsets of its Word box from its Typst box.
#[derive(Debug, Clone)]
pub struct Elem {
    pub blocks: Vec<Block>,
    pub top: f64,
    pub bottom: f64,
}

impl Elem {
    /// An element whose Word box coincides with its Typst box (tables).
    pub fn exact(blocks: Vec<Block>) -> Self {
        Self { blocks, top: 0.0, bottom: 0.0 }
    }
}

/// Offsets for a paragraph whose lines are `height` tall (top edge to bottom
/// edge), `top_edge` from line top to baseline, separated by `leading`.
pub fn paragraph_offsets(height: f64, top_edge: f64, leading: f64) -> (f64, f64) {
    let line = height + leading;
    let top = top_edge - BASELINE_RATIO * line;
    (top, top + leading)
}

/// A resolved flow: Word blocks plus the offsets of the whole flow relative
/// to the Typst container it came from.
#[derive(Debug, Clone, Default)]
pub struct Resolved {
    pub blocks: Vec<Block>,
    /// Word position of the first block's top relative to the container top.
    /// May be negative; the caller must absorb it (margin, cell inset, ...).
    pub top: f64,
    /// Word bottom minus Typst content bottom.
    pub bottom: f64,
    /// Spacing drift that could not be represented (negative gaps), in points.
    pub drift: f64,
}

#[derive(Debug)]
enum Item {
    Abs(f64, u8),
    Elem(Elem),
    Break,
    Anchor(Vec<Drawing>),
}

/// Applies Typst's weak-spacing rules to a flow.
fn distribute(items: Vec<FlowItem>) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    for item in items {
        match item {
            FlowItem::Elem(elem) => out.push(Item::Elem(elem)),
            FlowItem::Anchor(drawings) => out.push(Item::Anchor(drawings)),
            FlowItem::PageBreak => {
                trim_weak(&mut out);
                out.push(Item::Break);
            }
            FlowItem::Space { amount, weakness: 0 } => out.push(Item::Abs(amount, 0)),
            FlowItem::Space { amount, weakness } => {
                if keep_weak(&mut out, amount, weakness) {
                    out.push(Item::Abs(amount, weakness));
                }
            }
        }
    }
    // Trailing weak spacing is trimmed at the end of a container.
    trim_weak(&mut out);
    out
}

/// Removes trailing weak spacing; anchors take no space and are skipped.
fn trim_weak(out: &mut Vec<Item>) {
    let mut i = out.len();
    while i > 0 {
        match out[i - 1] {
            Item::Anchor(_) => i -= 1,
            Item::Abs(_, w) if w > 0 => {
                out.remove(i - 1);
                i -= 1;
            }
            _ => break,
        }
    }
}

/// Mirrors `Distributor::keep_weak_rel_spacing`.
fn keep_weak(out: &mut [Item], amount: f64, weakness: u8) -> bool {
    for item in out.iter_mut().rev() {
        match item {
            Item::Abs(prev, prev_weakness) if *prev_weakness > 0 => {
                if weakness <= *prev_weakness && (weakness < *prev_weakness || amount > *prev) {
                    *item = Item::Abs(amount, weakness);
                }
                return false;
            }
            Item::Abs(_, _) | Item::Anchor(_) => {}
            Item::Elem(_) => return true,
            Item::Break => return false,
        }
    }
    false
}

/// Resolves a flow into Word blocks with spacing that reproduces Typst's
/// baseline positions.
pub fn resolve(items: Vec<FlowItem>) -> Resolved {
    let mut resolved = Resolved::default();
    let mut gap = 0.0;
    let mut prev_bottom: Option<f64> = None;
    let mut prev_was_table = false;
    let mut after_break = false;
    // Drawings waiting for a paragraph, and where the current page starts.
    let mut pending: Vec<Drawing> = Vec::new();
    let mut page_start = 0;

    for item in distribute(items) {
        match item {
            Item::Abs(amount, _) => gap += amount,
            Item::Anchor(mut drawings) => pending.append(&mut drawings),
            Item::Break => {
                attach_on_page(&mut resolved.blocks[page_start..], &mut pending);
                flush_spacer(&mut resolved.blocks, &mut pending);
                page_start = resolved.blocks.len();
                // The next element starts a page: it sits at the top margin,
                // which is already shifted for the common paragraph offset.
                gap = 0.0;
                after_break = true;
            }
            Item::Elem(elem) if elem.blocks.is_empty() => {
                // Empty content still occupies its Typst position.
                let _ = elem;
            }
            Item::Elem(mut elem) => {
                attach_first(&mut elem.blocks, &mut pending);
                match prev_bottom {
                    None => {
                        after_break = false;
                        resolved.top = gap + elem.top;
                    }
                    Some(_) if std::mem::take(&mut after_break) => {
                        set_space_before(&mut elem.blocks, gap);
                    }
                    Some(bottom) => {
                        let space = gap + elem.top - bottom;
                        let starts_with_table = matches!(elem.blocks.first(), Some(Block::Table(_)));
                        if space < 0.0 {
                            resolved.drift += -space;
                        }
                        if starts_with_table && (prev_was_table || space > 0.0) {
                            // Tables cannot carry spacing, and adjacent tables
                            // would merge: separate them with a spacer.
                            let height = space.max(MIN_SPACER);
                            resolved.blocks.push(spacer(height));
                        } else {
                            set_space_before(&mut elem.blocks, space.max(0.0));
                        }
                    }
                }
                prev_was_table = matches!(elem.blocks.last(), Some(Block::Table(_)));
                prev_bottom = Some(elem.bottom);
                resolved.blocks.append(&mut elem.blocks);
                gap = 0.0;
            }
        }
    }
    attach_on_page(&mut resolved.blocks[page_start..], &mut pending);
    flush_spacer(&mut resolved.blocks, &mut pending);
    // Remaining (strong) spacing extends the Typst box below the last block.
    resolved.bottom = prev_bottom.unwrap_or(0.0) - gap;
    if prev_bottom.is_none() {
        resolved.top = gap;
    }
    resolved
}

/// Attaches pending drawings to the first top-level paragraph of `blocks`.
fn attach_first(blocks: &mut [Block], pending: &mut Vec<Drawing>) {
    if pending.is_empty() {
        return;
    }
    if let Some(par) = blocks.iter_mut().find_map(|b| match b {
        Block::Paragraph(par) => Some(par),
        Block::Table(_) => None,
    }) {
        prepend_drawings(par, pending);
    }
}

/// Attaches pending drawings to the last top-level paragraph of `blocks`
/// (the blocks of the current page).
fn attach_on_page(blocks: &mut [Block], pending: &mut Vec<Drawing>) {
    if pending.is_empty() {
        return;
    }
    if let Some(par) = blocks.iter_mut().rev().find_map(|b| match b {
        Block::Paragraph(par) => Some(par),
        Block::Table(_) => None,
    }) {
        prepend_drawings(par, pending);
    }
}

/// Gives drawings still pending a minimal paragraph of their own.
fn flush_spacer(blocks: &mut Vec<Block>, pending: &mut Vec<Drawing>) {
    if pending.is_empty() {
        return;
    }
    let mut block = spacer(MIN_SPACER);
    if let Block::Paragraph(par) = &mut block {
        prepend_drawings(par, pending);
    }
    blocks.push(block);
}

fn prepend_drawings(par: &mut Paragraph, pending: &mut Vec<Drawing>) {
    let drawings = pending.drain(..).map(Inline::Drawing);
    par.inlines.splice(0..0, drawings);
}

/// Fits content into a cell with `padding` (top, bottom). The content's
/// Word box starts `top` and ends `bottom` points from its Typst box.
/// Word cannot start text above a cell's top edge, so a top deficit is made
/// up by raising the text's baseline instead; the content then sits that
/// much lower, which the bottom padding absorbs. Returns the new padding.
pub fn fit_in_cell(padding: (f64, f64), top: f64, bottom: f64, blocks: &mut [Block]) -> (f64, f64) {
    let wanted = padding.0 + top;
    let deficit = (-wanted).max(0.0);
    if deficit > 0.1 {
        raise_blocks(blocks, deficit);
    }
    (wanted.max(0.0), (padding.1 - bottom - deficit).max(0.0))
}

/// Raises the baseline of all text in `blocks` by `amount` points.
pub fn raise_blocks(blocks: &mut [Block], amount: f64) {
    for block in blocks {
        match block {
            Block::Paragraph(par) => {
                for inline in &mut par.inlines {
                    if let crate::model::Inline::Text { props, .. }
                    | crate::model::Inline::Tab { props }
                    | crate::model::Inline::Field { props, .. } = inline
                    {
                        props.raise = Some(props.raise.unwrap_or(0.0) + amount);
                    }
                }
            }
            Block::Table(table) => {
                for row in &mut table.rows {
                    for cell in &mut row.cells {
                        raise_blocks(&mut cell.blocks, amount);
                    }
                }
            }
        }
    }
}

/// Sets the space before the first block, which must be a paragraph.
pub fn set_space_before(blocks: &mut [Block], space: f64) {
    if let Some(Block::Paragraph(par)) = blocks.first_mut() {
        par.props.space_before += space;
    }
}

/// An empty paragraph of exactly `height` points.
pub fn spacer(height: f64) -> Block {
    Block::Paragraph(Paragraph {
        props: ParProps {
            line_exact: Some(height.max(MIN_SPACER)),
            mark: RunProps { size: Some(1.0), ..Default::default() },
            ..Default::default()
        },
        inlines: vec![],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Inline, Table};

    fn par(top: f64, bottom: f64) -> FlowItem {
        FlowItem::Elem(Elem {
            blocks: vec![Block::Paragraph(Paragraph {
                inlines: vec![Inline::Break],
                ..Default::default()
            })],
            top,
            bottom,
        })
    }

    fn table() -> FlowItem {
        FlowItem::Elem(Elem::exact(vec![Block::Table(Table {
            columns: vec![10.0],
            rows: vec![],
            align: Default::default(),
            keep_together: false,
        })]))
    }

    fn space(amount: f64, weakness: u8) -> FlowItem {
        FlowItem::Space { amount, weakness }
    }

    fn befores(r: &Resolved) -> Vec<f64> {
        r.blocks
            .iter()
            .map(|b| match b {
                Block::Paragraph(p) => p.props.space_before,
                Block::Table(_) => -1.0,
            })
            .collect()
    }

    #[test]
    fn weak_spacing_collapses_to_maximum() {
        let r = resolve(vec![par(0.0, 0.0), space(5.0, 4), space(9.0, 4), par(0.0, 0.0)]);
        assert_eq!(befores(&r), vec![0.0, 9.0]);
    }

    #[test]
    fn stronger_weak_spacing_wins_regardless_of_size() {
        // Custom block spacing (weakness 3) beats paragraph spacing (4).
        let r = resolve(vec![par(0.0, 0.0), space(20.0, 4), space(2.0, 3), par(0.0, 0.0)]);
        assert_eq!(befores(&r), vec![0.0, 2.0]);
    }

    #[test]
    fn strong_spacing_adds_to_weak_spacing() {
        let r = resolve(vec![par(0.0, 0.0), space(12.0, 4), space(24.0, 0), par(0.0, 0.0)]);
        assert_eq!(befores(&r), vec![0.0, 36.0]);
    }

    #[test]
    fn weak_spacing_at_start_and_end_is_dropped() {
        let r = resolve(vec![space(12.0, 4), par(0.0, 0.0), space(12.0, 4)]);
        assert_eq!(r.top, 0.0);
        assert_eq!(r.bottom, 0.0);
    }

    #[test]
    fn strong_spacing_at_start_moves_content_down() {
        let r = resolve(vec![space(24.0, 0), par(-9.6, 2.4)]);
        assert!((r.top - 14.4).abs() < 1e-9);
    }

    #[test]
    fn paragraph_offsets_cancel_between_identical_paragraphs() {
        // 24pt pitch: 13.28pt of text plus 10.72pt leading.
        let (top, bottom) = paragraph_offsets(13.28, 10.69, 10.72);
        let r = resolve(vec![
            par(top, bottom),
            space(10.72, 4),
            par(top, bottom),
        ]);
        // Spacing equal to leading means no extra space in Word.
        assert!(befores(&r)[1].abs() < 1e-9);
    }

    #[test]
    fn negative_gaps_are_reported_as_drift() {
        let r = resolve(vec![par(0.0, 12.0), space(2.0, 4), par(0.0, 0.0)]);
        assert_eq!(befores(&r), vec![0.0, 0.0]);
        assert!((r.drift - 10.0).abs() < 1e-9);
    }

    #[test]
    fn adjacent_tables_get_a_spacer() {
        let r = resolve(vec![table(), table()]);
        assert_eq!(r.blocks.len(), 3);
        assert!(matches!(r.blocks[1], Block::Paragraph(_)));
    }

    #[test]
    fn spacing_before_a_table_becomes_a_spacer() {
        let r = resolve(vec![par(0.0, 0.0), space(24.0, 0), table()]);
        match &r.blocks[1] {
            Block::Paragraph(p) => assert_eq!(p.props.line_exact, Some(24.0)),
            Block::Table(_) => panic!("expected spacer"),
        }
    }
}
