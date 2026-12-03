//! Block-level conversion: paragraphs, spacing, blocks and page breaks.

use typst::diag::SourceResult;
use typst::foundations::{Content, Packed, Resolve, Smart, StyleChain};
use typst::introspection::{Locator, SplitLocator, Tag, TagElem};
use typst::layout::{
    Abs, AlignElem, BlockBody, BlockElem, ColbreakElem, FixedAlignment, PadElem, PagebreakElem,
    PlaceElem, Sizing, Spacing, VElem,
};
use typst::model::{HeadingElem, ParElem};
use typst::text::TextElem;
use typst::routines::{Arenas, FragmentKind, Pair};
use typst::visualize::{FixedStroke, Stroke};

use super::{Converter, linked, measured};
use super::flow::{self, Elem, FlowItem};
use super::text::{LineMetrics, line_metrics, paint_rgb, run_props};
use crate::library::unwrap_marker;
use crate::model::*;

/// Extra room on each side of narrowed centered paragraphs.
const CENTER_SLACK: f64 = 18.0;

/// Extra room past the free edge of narrowed paragraphs, absorbing small
/// differences between Typst's and Word's text measurement.
const WRAP_SLACK: f64 = 3.0;

/// Per-flow state carried between siblings.
#[derive(Default)]
pub(super) struct FlowState {
    /// Whether the previous sibling was a paragraph (for first-line indent).
    consecutive_par: bool,
    /// Outline level of a heading whose start tag was just seen.
    heading: Option<u8>,
    page_break: bool,
    /// Whether content was emitted since the start or the last page break.
    page_has_content: bool,
}

impl Converter<'_, '_> {
    /// Converts block-level pairs into flow items for a container `width`
    /// points wide.
    pub fn flow(
        &mut self,
        locator: &mut SplitLocator,
        pairs: &[Pair],
        width: f64,
    ) -> SourceResult<Vec<FlowItem>> {
        let mut state = FlowState::default();
        let mut items = Vec::new();
        self.flow_into(locator, pairs, width, &mut state, &mut items)?;
        Ok(items)
    }

    /// Like [`Self::flow`], appending to existing items and state.
    pub(super) fn flow_into(
        &mut self,
        locator: &mut SplitLocator,
        pairs: &[Pair],
        width: f64,
        state: &mut FlowState,
        items: &mut Vec<FlowItem>,
    ) -> SourceResult<()> {
        for &(child, styles) in pairs {
            self.flow_child(locator, child, styles, width, state, items)?;
        }
        Ok(())
    }

    fn flow_child(
        &mut self,
        locator: &mut SplitLocator,
        child: &Content,
        styles: StyleChain,
        width: f64,
        state: &mut FlowState,
        items: &mut Vec<FlowItem>,
    ) -> SourceResult<()> {
        if let Some(tag) = child.to_packed::<TagElem>() {
            self.measure_base = tag.tag.location();
            if let Tag::Start(elem, _) = &tag.tag
                && let Some(heading) = elem.to_packed::<HeadingElem>()
            {
                let level = heading.resolve_level(styles).get().min(9) as u8;
                state.heading = Some(level - 1);
            }
        } else if let Some(v) = child.to_packed::<VElem>() {
            let amount = spacing_amount(&v.amount, styles, width);
            items.push(FlowItem::Space { amount, weakness: v.weak.get(styles) as u8 });
        } else if let Some(par) = child.to_packed::<ParElem>() {
            // Like Typst's flow, each paragraph and block draws one locator
            // slot and splits it for its body, so locations (and thus
            // `context`, counters and queries) match the paged layout.
            let spacing = par.spacing.resolve(styles).to_pt();
            let consecutive = state.consecutive_par;
            let base = self.measure_base;
            let _ = locator.next(&child.span());
            let elem = measured(base, child.span(), |locator| {
                self.par(locator, par, styles, width, consecutive)
            })?;
            items.push(FlowItem::Space { amount: spacing, weakness: 4 });
            push_elem(items, state, elem);
            items.push(FlowItem::Space { amount: spacing, weakness: 4 });
            state.consecutive_par = true;
        } else if let Some(block) = child.to_packed::<BlockElem>() {
            items.push(block_spacing(block.above.get(styles), styles));
            let base = self.measure_base;
            let _ = locator.next(&child.span());
            let elem = measured(base, child.span(), |locator| {
                let locator = locator.next(&());
                self.block(locator, block, styles, width)
            })?;
            push_elem(items, state, elem);
            items.push(block_spacing(block.below.get(styles), styles));
            state.consecutive_par = false;
        } else if let Some(pagebreak) = child.to_packed::<PagebreakElem>() {
            // Boundary breaks are inserted by Typst around page set rules;
            // they do not start a page by themselves.
            if pagebreak.boundary.get(styles) {
                return Ok(());
            }
            // A weak break only ends a page that has content.
            if pagebreak.weak.get(styles) && !state.page_has_content {
                return Ok(());
            }
            state.page_has_content = false;
            // Typst starts a new page here: weak spacing around the break
            // disappears, which the flow models with a break item.
            state.page_break = true;
            state.consecutive_par = false;
            items.push(FlowItem::PageBreak);
        } else if child.is::<ColbreakElem>() {
            // Columns are not supported; a column break has no Word equivalent.
        } else if child.is::<PlaceElem>() {
            // The preceding start tag carries the element's location.
            match self.placed.remove(&self.measure_base) {
                Some(drawings) if !drawings.is_empty() => items.push(FlowItem::Anchor(drawings)),
                Some(_) => {}
                None => self.warn(child.span(), "could not find placed content in the layout"),
            }
        } else {
            let mut sub = locator.next(&child.span()).split();
            let elem = self.fallback_block(&mut sub, child, styles, width)?;
            push_elem(items, state, elem);
        }
        Ok(())
    }

    /// Converts a paragraph.
    fn par(
        &mut self,
        locator: &mut SplitLocator,
        par: &Packed<ParElem>,
        styles: StyleChain,
        width: f64,
        consecutive: bool,
    ) -> SourceResult<Elem> {
        let arenas = Arenas::default();
        let pairs = self.realize_par(locator, &arenas, &par.body, styles)?;
        let leading = par.leading.resolve(styles).to_pt();
        self.lines_to_paragraph(locator, &pairs, styles, width, leading, Some(consecutive))
    }

    /// Builds a Word paragraph from inline pairs laid out with `leading`.
    /// `par` is `Some(consecutive)` for a real Typst paragraph and `None` for
    /// bare inline lines (e.g. a block with only inline content), which Typst
    /// never gives a first-line indent.
    pub fn lines_to_paragraph(
        &mut self,
        locator: &mut SplitLocator,
        pairs: &[Pair],
        styles: StyleChain,
        width: f64,
        leading: f64,
        par: Option<bool>,
    ) -> SourceResult<Elem> {
        let out = self.inlines(locator, pairs, width)?;
        let metrics = self.paragraph_metrics(pairs, styles);
        let mut props = par_props(styles, par);
        props.line_exact = Some(metrics.height() + leading);
        if matches!(props.align, Align::Right | Align::Center) {
            props.indent_right += out.trailing;
        }
        if out.fr {
            props.right_tabs.push(width - props.indent_left - props.indent_right);
        }
        let (top, bottom) = flow::paragraph_offsets(metrics.height(), metrics.top_edge, leading);
        self.par_tops.push(top);
        let par = Paragraph { props, inlines: out.inlines };
        Ok(Elem { blocks: vec![Block::Paragraph(par)], top, bottom })
    }

    /// Line metrics of a paragraph: like Typst, a line is as tall as the
    /// tallest text on it, so take the maximum over the paragraph's text.
    fn paragraph_metrics(&self, pairs: &[Pair], styles: StyleChain) -> LineMetrics {
        let world = self.engine.world;
        pairs
            .iter()
            .filter(|(content, _)| content.is::<TextElem>())
            .map(|&(_, styles)| line_metrics(world, styles))
            .reduce(|a, b| LineMetrics {
                top_edge: a.top_edge.max(b.top_edge),
                bottom_edge: a.bottom_edge.max(b.bottom_edge),
                space: a.space,
            })
            .unwrap_or_else(|| line_metrics(world, styles))
    }

    /// Converts a block.
    fn block(
        &mut self,
        locator: Locator,
        block: &Packed<BlockElem>,
        styles: StyleChain,
        width: f64,
    ) -> SourceResult<Elem> {
        let body = match block.body.get_ref(styles) {
            None => return Ok(Elem::exact(vec![])),
            Some(BlockBody::Content(body)) => body,
            Some(_) => {
                return self.fallback_block(&mut locator.split(), block.pack_ref(), styles, width);
            }
        };
        if let Some(inner) = unwrap_marker(body) {
            // Grid and list layouters split the block's locator directly.
            return self.structured(&mut locator.split(), inner, styles, width);
        }

        let mut frame = BlockFrame::of(block, styles, width);
        let breakable = block.breakable.get(styles);
        let inner_width = frame.width - frame.inset.left - frame.inset.right;

        // Typst lays out auto-width blocks without horizontal expansion: the
        // block is as wide as its content, positioned by the outer alignment.
        // Typst's own layout of the body gives that width (and the natural
        // height needed for fixed-height blocks).
        let auto_width = block.width.get(styles).is_auto();
        let natural = if auto_width || frame.height.is_some() {
            // Measure with a throwaway locator so the real one is untouched.
            let mut probe = Locator::root().split();
            Some(self.layout_with_paged_rules(&mut probe, body, styles, inner_width, false)?)
        } else {
            None
        };
        if auto_width && let Some(natural) = &natural {
            let measured = natural.width().to_pt() + frame.inset.left + frame.inset.right;
            frame.width = measured.min(width);
        }
        let inner_width = frame.width - frame.inset.left - frame.inset.right;

        if frame.is_invisible() {
            let mut elem =
                linked(locator, |locator| self.content_flow(locator, body, styles, inner_width))?;
            indent_for_width(&mut elem.blocks, width, frame.width, block_align(styles));
            if let (Some(height), Some(natural)) = (frame.height, &natural) {
                fill_to_height(natural.height().to_pt(), height, &mut elem);
            }
            if !breakable {
                keep_together(&mut elem.blocks);
            }
            return Ok(elem);
        }

        // A stroked, filled or padded block becomes a one-cell table.
        let content = linked(locator, |locator| self.content_flow(locator, body, styles, inner_width))?;
        let cell = frame.cell(content);
        let row = Row {
            height_exact: frame.height,
            cant_split: !breakable,
            cells: vec![cell],
            ..Default::default()
        };
        let table = Table {
            columns: vec![frame.width],
            rows: vec![row],
            align: block_align(styles),
            keep_together: !breakable,
        };
        Ok(Elem::exact(vec![Block::Table(table)]))
    }

    /// Converts padded content: horizontal padding becomes paragraph
    /// indents, vertical padding shifts the content within its box.
    pub fn pad(
        &mut self,
        locator: &mut SplitLocator,
        pad: &Packed<PadElem>,
        styles: StyleChain,
        width: f64,
    ) -> SourceResult<Elem> {
        let base = Abs::pt(width);
        let left = pad.left.resolve(styles).relative_to(base).to_pt();
        let right = pad.right.resolve(styles).relative_to(base).to_pt();
        // Vertical ratios are relative to the region height, which a Word
        // flow does not have; only their absolute part is kept.
        let top = pad.top.resolve(styles).abs.to_pt();
        let bottom = pad.bottom.resolve(styles).abs.to_pt();
        let inner = (width - left - right).max(1.0);
        let mut elem = self.content_flow(locator, &pad.body, styles, inner)?;
        if elem.blocks.is_empty() && top + bottom > flow::MIN_SPACER {
            return Ok(Elem::exact(vec![flow::spacer(top + bottom)]));
        }
        indent_blocks(&mut elem.blocks, left, right);
        elem.top += top;
        elem.bottom -= bottom;
        Ok(elem)
    }

    /// Converts arbitrary block content into one flow element.
    pub fn content_flow(
        &mut self,
        locator: &mut SplitLocator,
        body: &Content,
        styles: StyleChain,
        width: f64,
    ) -> SourceResult<Elem> {
        let arenas = Arenas::default();
        let (pairs, kind) = self.realize_fragment(locator, &arenas, body, styles)?;
        if kind == FragmentKind::Inline {
            // Inline-only content is laid out as lines without paragraph
            // spacing, using the paragraph leading.
            // Like Typst, take the styles shared by all inline children: set
            // rules inside the block apply to them.
            let styles = StyleChain::trunk_from_pairs(&pairs).unwrap_or(styles);
            let leading = styles.resolve(ParElem::leading).to_pt();
            return self.lines_to_paragraph(locator, &pairs, styles, width, leading, None);
        }
        // Typst's flow layout draws one more locator level for its children.
        let mut children = locator.next(&()).split();
        let items = self.flow(&mut children, &pairs, width)?;
        let resolved = flow::resolve(items);
        Ok(Elem { blocks: resolved.blocks, top: resolved.top, bottom: resolved.bottom })
    }
}

/// Applies pending heading / page-break state and pushes the element.
fn push_elem(items: &mut Vec<FlowItem>, state: &mut FlowState, mut elem: Elem) {
    if let Some(level) = state.heading.take()
        && let Some(Block::Paragraph(par)) = elem.blocks.first_mut()
    {
        par.props.outline_level = Some(level);
        par.props.keep_next = true;
    }
    if std::mem::take(&mut state.page_break) {
        match elem.blocks.first_mut() {
            Some(Block::Paragraph(par)) => par.props.page_break_before = true,
            _ => {
                let mut spacer = flow::spacer(flow::MIN_SPACER);
                if let Block::Paragraph(par) = &mut spacer {
                    par.props.page_break_before = true;
                }
                elem.blocks.insert(0, spacer);
            }
        }
    }
    state.page_has_content = true;
    items.push(FlowItem::Elem(elem));
}

/// Pads converted content of an invisible fixed-height block with a spacer
/// so that whatever follows starts where Typst puts it. `natural` is the
/// content height in Typst's layout.
fn fill_to_height(natural: f64, height: f64, elem: &mut Elem) {
    if elem.blocks.is_empty() {
        *elem = Elem::exact(vec![flow::spacer(height)]);
        return;
    }
    let word_bottom = natural + elem.bottom;
    let filler = height - word_bottom;
    if filler > flow::MIN_SPACER {
        elem.blocks.push(flow::spacer(filler));
        elem.bottom = 0.0;
    } else {
        elem.bottom = word_bottom - height;
    }
}

/// Narrows paragraphs of a block that is less wide than its container,
/// placing it according to the block's alignment.
fn indent_for_width(blocks: &mut [Block], container: f64, width: f64, align: Align) {
    let spare = container - width;
    if spare <= 0.01 {
        return;
    }
    let left = match align {
        Align::Right => spare,
        Align::Center => spare / 2.0,
        _ => 0.0,
    };
    let right = spare - left;
    for block in blocks {
        match block {
            Block::Paragraph(par) => {
                // Only the edge a paragraph is anchored to must be exact; the
                // other edge gets slack so Word's text measurement can never
                // force an extra line break.
                // Typst wrapped the text against the container width, so
                // only the edge a paragraph is anchored to is narrowed; the
                // free edge stays at the container edge plus a little slack,
                // so Word's slightly different text measurement never forces
                // an extra line break. Centered text keeps its center.
                let (l, r) = match par.props.align {
                    Align::Left | Align::Justify => (left, -WRAP_SLACK),
                    Align::Right => (-WRAP_SLACK, right),
                    Align::Center => {
                        // Widen symmetrically (into the margin if needed, via
                        // a negative indent) so the center stays put.
                        let center = left + width / 2.0;
                        let half = center.min(container - center).max(width / 2.0 + CENTER_SLACK);
                        (center - half, container - center - half)
                    }
                };
                par.props.indent_left += l;
                par.props.indent_right += r;
            }
            Block::Table(table) => {
                if table.align == Align::Left {
                    table.align = align;
                }
            }
        }
    }
}

/// Shifts the edges of padded paragraphs inward. Tables keep their
/// position, since Word tables have no matching indent here.
fn indent_blocks(blocks: &mut [Block], left: f64, right: f64) {
    for block in blocks {
        if let Block::Paragraph(par) = block {
            par.props.indent_left += left;
            par.props.indent_right += right;
        }
    }
}

/// Keeps a run of blocks on one page.
fn keep_together(blocks: &mut [Block]) {
    let count = blocks.len();
    for (i, block) in blocks.iter_mut().enumerate() {
        match block {
            Block::Paragraph(par) => {
                par.props.keep_lines = true;
                par.props.keep_next |= i + 1 < count;
            }
            Block::Table(table) => table.keep_together = true,
        }
    }
}

/// Typst's spacing around blocks: auto spacing is paragraph spacing
/// (weakness 4), custom spacing is weakness 3.
fn block_spacing(amount: Smart<Spacing>, styles: StyleChain) -> FlowItem {
    match amount {
        Smart::Auto => FlowItem::Space {
            amount: styles.resolve(ParElem::spacing).to_pt(),
            weakness: 4,
        },
        Smart::Custom(Spacing::Rel(rel)) => FlowItem::Space {
            amount: rel.abs.resolve(styles).to_pt(),
            weakness: 3,
        },
        Smart::Custom(Spacing::Fr(_)) => FlowItem::Space { amount: 0.0, weakness: 2 },
    }
}

/// Resolves vertical or horizontal spacing to points.
pub fn spacing_amount(spacing: &Spacing, styles: StyleChain, base: f64) -> f64 {
    match spacing {
        Spacing::Rel(rel) => rel.abs.resolve(styles).to_pt() + rel.rel.get() * base,
        Spacing::Fr(_) => 0.0,
    }
}

/// Paragraph properties from the styles in effect.
pub fn par_props(styles: StyleChain, par: Option<bool>) -> ParProps {
    let mut props = ParProps { align: text_align(styles), mark: run_props(styles), ..Default::default() };
    let first = styles.get(ParElem::first_line_indent);
    let start_aligned = matches!(props.align, Align::Left | Align::Justify);
    if let Some(consecutive) = par
        && (first.all() || consecutive)
        && start_aligned
    {
        props.indent_first = first.amount().resolve(styles).to_pt();
    }
    let hanging = styles.resolve(ParElem::hanging_indent).to_pt();
    if hanging > 0.0 {
        props.indent_left += hanging;
        props.indent_first = -hanging;
    }
    props
}

/// Word justification leaves the last line at the start, while Typst aligns
/// it per `align`; so justify only start-aligned text.
fn text_align(styles: StyleChain) -> Align {
    match styles.resolve(AlignElem::alignment).x {
        FixedAlignment::Start if styles.get(ParElem::justify) => Align::Justify,
        FixedAlignment::Start => Align::Left,
        FixedAlignment::Center => Align::Center,
        FixedAlignment::End => Align::Right,
    }
}

/// Horizontal alignment of a block within its container.
pub fn block_align(styles: StyleChain) -> Align {
    match styles.resolve(AlignElem::alignment).x {
        FixedAlignment::Start => Align::Left,
        FixedAlignment::Center => Align::Center,
        FixedAlignment::End => Align::Right,
    }
}

/// Converts a resolved stroke into a border.
pub fn border(stroke: &FixedStroke) -> Border {
    Border {
        width: stroke.thickness.to_pt(),
        color: paint_rgb(&stroke.paint).unwrap_or(Rgb::BLACK),
    }
}

/// A border for a stroke that actually draws something.
pub fn visible_border(stroke: &FixedStroke) -> Option<Border> {
    (stroke.thickness.to_pt() > 0.0).then(|| border(stroke))
}

/// The box properties of a block.
pub struct BlockFrame {
    pub width: f64,
    pub height: Option<f64>,
    pub inset: Sides,
    pub borders: CellBorders,
    pub fill: Option<Rgb>,
}

impl BlockFrame {
    pub fn of(block: &Packed<BlockElem>, styles: StyleChain, container: f64) -> Self {
        let width = match block.width.get(styles) {
            Smart::Custom(rel) => rel.abs.resolve(styles).to_pt() + rel.rel.get() * container,
            Smart::Auto => container,
        };
        let height = match block.height.get(styles) {
            Sizing::Rel(rel) => Some(rel.abs.resolve(styles).to_pt()),
            _ => None,
        };
        let inset = block.inset.resolve(styles).unwrap_or_default();
        let inset = Sides {
            top: inset.top.abs.to_pt() + inset.top.rel.get() * container,
            right: inset.right.abs.to_pt() + inset.right.rel.get() * container,
            bottom: inset.bottom.abs.to_pt() + inset.bottom.rel.get() * container,
            left: inset.left.abs.to_pt() + inset.left.rel.get() * container,
        };
        let stroke = block
            .stroke
            .resolve(styles)
            .unwrap_or_default()
            .map(|s| s.map(Stroke::unwrap_or_default));
        let borders = CellBorders {
            top: stroke.top.as_ref().and_then(visible_border),
            right: stroke.right.as_ref().and_then(visible_border),
            bottom: stroke.bottom.as_ref().and_then(visible_border),
            left: stroke.left.as_ref().and_then(visible_border),
        };
        let fill = block.fill.get_cloned(styles).as_ref().and_then(paint_rgb);
        Self { width, height, inset, borders, fill }
    }

    /// Whether the block draws nothing and does not pad its content, so its
    /// content can be emitted directly into the surrounding flow.
    pub fn is_invisible(&self) -> bool {
        self.fill.is_none() && self.borders == CellBorders::default() && self.inset == Sides::default()
    }

    /// Whether the block is purely structural (no visible box or fixed size).
    pub fn is_plain(&self) -> bool {
        self.height.is_none() && self.is_invisible()
    }

    /// Wraps converted content in a table cell carrying this frame.
    pub fn cell(&self, mut content: Elem) -> Cell {
        let mut margin = self.inset;
        // Absorb the content's offsets into the cell padding.
        (margin.top, margin.bottom) =
            flow::fit_in_cell((margin.top, margin.bottom), content.top, content.bottom, &mut content.blocks);
        Cell {
            blocks: content.blocks,
            borders: self.borders,
            margin,
            col_span: 1,
            fill: self.fill,
            valign: VAlign::Top,
            v_merge: None,
        }
    }
}
