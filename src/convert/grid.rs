//! Grids, tables and lines.
//!
//! Grids and tables are converted from Typst's resolved cell grid, which
//! already accounts for spans, gutters, per-cell overrides and `Celled`
//! functions. Gutter tracks become real (empty) Word columns and rows so the
//! geometry is preserved exactly.

use typst::diag::SourceResult;
use typst::foundations::{Content, Packed, Resolve, Smart, StyleChain};
use std::collections::HashMap;

use typst::introspection::{Locator, SplitLocator, TagElem};
use typst::layout::{
    Alignment, BlockBody, BlockElem, GridCell, GridElem, PadElem, Sizing, VAlignment,
};
use typst::layout::resolve::{Cell as ResolvedCell, CellGrid, Entry};
use typst::model::{EnumElem, ListElem, TableCell, TableElem};
use typst::routines::Arenas;
use typst::visualize::LineElem;

use super::{Converter, linked};
use super::block::{BlockFrame, block_align, border, visible_border};
use super::flow::Elem;
use super::text::paint_rgb;
use crate::model::*;

impl Converter<'_, '_> {
    /// Converts an element wrapped by the DOCX library's replaced rules.
    pub fn structured(
        &mut self,
        locator: &mut SplitLocator,
        inner: &Content,
        styles: StyleChain,
        width: f64,
    ) -> SourceResult<Elem> {
        if let Some(grid) = inner.to_packed::<GridElem>() {
            match grid.grid.as_ref() {
                Some(cells) => self.cell_grid(locator, cells, styles, width),
                None => self.content_flow(locator, inner, styles, width),
            }
        } else if let Some(table) = inner.to_packed::<TableElem>() {
            match table.grid.as_ref() {
                Some(cells) => self.cell_grid(locator, cells, styles, width),
                None => self.content_flow(locator, inner, styles, width),
            }
        } else if let Some(line) = inner.to_packed::<LineElem>() {
            self.line(locator, line, styles, width)
        } else if let Some(list) = inner.to_packed::<ListElem>() {
            self.list(locator, list, styles, width)
        } else if let Some(list) = inner.to_packed::<EnumElem>() {
            self.enumeration(locator, list, styles, width)
        } else if let Some(pad) = inner.to_packed::<PadElem>() {
            self.pad(locator, pad, styles, width)
        } else {
            self.fallback_block(locator, inner, styles, width)
        }
    }

    fn cell_grid(
        &mut self,
        locator: &mut SplitLocator,
        grid: &CellGrid,
        styles: StyleChain,
        width: f64,
    ) -> SourceResult<Elem> {
        if grid.hlines.iter().chain(&grid.vlines).any(|lines| !lines.is_empty()) {
            self.warn(typst::syntax::Span::detached(), "grid.hline/vline are not converted yet");
        }
        let all_columns = track_widths(&grid.cols, styles, width);
        // Zero-width gutter columns are dropped; Word cannot render them.
        let keep: Vec<bool> = all_columns
            .iter()
            .enumerate()
            .map(|(x, w)| !(grid.is_gutter_track(x) && *w < 0.01))
            .collect();
        // Like Typst's grid layouter, draw one locator per cell up front.
        let mut cell_locators = HashMap::new();
        for y in 0..grid.rows.len() {
            for x in 0..grid.cols.len() {
                if let Some(Entry::Cell(cell)) = grid.entry(x, y) {
                    cell_locators.insert((x, y), locator.next(&cell.body.span()));
                }
            }
        }
        let mut rows = Vec::new();
        // Borders and fill of row-spanning cells, for their covered parts.
        let mut spans: HashMap<(usize, usize), (CellBorders, Option<Rgb>)> = HashMap::new();
        for (y, sizing) in grid.rows.iter().enumerate() {
            let height = fixed_size(sizing, styles);
            if grid.is_gutter_track(y) && height.is_some_and(|h| h < 0.01) {
                continue;
            }
            // Gutter rows hold no content and can be exact; content rows
            // use "at least" so Word grows instead of clipping overflow.
            let mut row = if grid.is_gutter_track(y) {
                Row { height_exact: height, ..Default::default() }
            } else {
                Row { height_min: height, ..Default::default() }
            };
            let mut x = 0;
            while x < all_columns.len() {
                let (span, cell) = match grid.entry(x, y) {
                    Some(Entry::Cell(cell)) => {
                        let span = grid.effective_colspan_of_cell(cell).min(all_columns.len() - x);
                        let cell_width: f64 = all_columns[x..x + span].iter().sum();
                        let cell_locator = cell_locators.remove(&(x, y)).unwrap_or_else(Locator::root);
                        let (mut converted, needed) = self.grid_cell(cell_locator, cell, styles, cell_width)?;
                        if let Some(needed) = needed {
                            row.height_exact = Some(row.height_exact.unwrap_or(0.0).max(needed));
                        }
                        if cell.rowspan.get() > 1 {
                            converted.v_merge = Some(VMerge::Restart);
                            spans.insert((x, y), (converted.borders, converted.fill));
                        }
                        (span, converted)
                    }
                    Some(Entry::Merged { .. }) => match grid.effective_parent_cell_position(x, y) {
                        // Covered by a cell spanning down from a row above.
                        Some(parent) if parent.y < y && parent.x == x => {
                            let span = grid
                                .cell(parent.x, parent.y)
                                .map_or(1, |c| grid.effective_colspan_of_cell(c))
                                .min(all_columns.len() - x);
                            let (borders, fill) = spans.get(&(parent.x, parent.y)).copied().unwrap_or_default();
                            (span, Cell { borders, fill, v_merge: Some(VMerge::Continue), ..Default::default() })
                        }
                        _ => (1, Cell::default()),
                    },
                    // Gutter track.
                    None => (1, Cell::default()),
                };
                let kept = keep[x..x + span].iter().filter(|k| **k).count();
                if kept > 0 {
                    row.cells.push(Cell { col_span: kept, ..cell });
                }
                x += span;
            }
            rows.push(row);
        }
        let columns: Vec<f64> =
            all_columns.into_iter().zip(&keep).filter(|(_, k)| **k).map(|(w, _)| w).collect();
        // Word rejects tables without rows, columns or cells.
        rows.retain(|row| !row.cells.is_empty());
        if rows.is_empty() || columns.is_empty() {
            return Ok(Elem::exact(vec![]));
        }
        let bottom = drawn_below(rows.last());
        let table = Table { columns, rows, align: block_align(styles), keep_together: false };
        Ok(Elem { blocks: vec![Block::Table(table)], top: 0.0, bottom })
    }

    /// Converts one resolved cell. Returns the cell and a required row height.
    fn grid_cell(
        &mut self,
        locator: Locator,
        cell: &ResolvedCell,
        styles: StyleChain,
        width: f64,
    ) -> SourceResult<(Cell, Option<f64>)> {
        // Mirror `layout_cell`: a slot for the cell's tag, then the body,
        // laid out as a (linked) fragment.
        let mut split = locator.relayout().split();
        reserve_cell_tag(self, &mut split, &cell.body);
        let body_locator = split.next(&cell.body.span());
        linked(body_locator, |locator| self.grid_cell_body(locator, cell, styles, width))
    }

    fn grid_cell_body(
        &mut self,
        locator: &mut SplitLocator,
        cell: &ResolvedCell,
        styles: StyleChain,
        width: f64,
    ) -> SourceResult<(Cell, Option<f64>)> {
        let (body, inset, align) = cell_parts(&cell.body, styles, width);
        let body = match align {
            Smart::Custom(align) => body.aligned(align),
            Smart::Auto => body,
        };
        let borders = CellBorders {
            top: cell.stroke.top.as_deref().and_then(|s| visible_border(&s.clone().unwrap_or_default())),
            right: cell.stroke.right.as_deref().and_then(|s| visible_border(&s.clone().unwrap_or_default())),
            bottom: cell.stroke.bottom.as_deref().and_then(|s| visible_border(&s.clone().unwrap_or_default())),
            left: cell.stroke.left.as_deref().and_then(|s| visible_border(&s.clone().unwrap_or_default())),
        };
        let base = Cell {
            borders,
            margin: inset,
            col_span: 1,
            fill: cell.fill.as_ref().and_then(paint_rgb),
            valign: valign(align),
            blocks: Vec::new(),
            v_merge: None,
        };

        // A cell holding exactly one visible block takes on that block's box.
        let inner_width = width - inset.left - inset.right;
        if let Some((block, block_styles)) = self.sole_block(locator, &body, styles)? {
            let frame = BlockFrame::of(&block, block_styles, inner_width);
            if !frame.is_plain()
                && let Some(BlockBody::Content(content)) = block.body.get_ref(block_styles)
            {
                let content_width = frame.width - frame.inset.left - frame.inset.right;
                // The block sits in the cell's flow: flow level, then block.
                let mut flow = locator.next(&()).split();
                let mut inner = flow.next(&block.span()).split();
                let elem = self.content_flow(&mut inner, content, block_styles, content_width)?;
                let merged = frame.cell(elem);
                let margin = Sides {
                    top: base.margin.top + merged.margin.top,
                    right: base.margin.right + merged.margin.right,
                    bottom: base.margin.bottom + merged.margin.bottom,
                    left: base.margin.left + merged.margin.left,
                };
                let height = frame.height.map(|h| h + inset.top + inset.bottom);
                let cell = Cell {
                    blocks: merged.blocks,
                    borders: merge_borders(base.borders, merged.borders),
                    margin,
                    fill: merged.fill.or(base.fill),
                    ..base
                };
                return Ok((cell, height));
            }
        }

        // Realize the cell element itself, as Typst does (its replaced rule
        // only applies the alignment).
        let elem = self.content_flow(locator, &cell.body, styles, inner_width)?;
        let mut cell = base;
        let mut blocks = elem.blocks;
        (cell.margin.top, cell.margin.bottom) = super::flow::fit_in_cell(
            (cell.margin.top, cell.margin.bottom),
            elem.top,
            elem.bottom,
            &mut blocks,
        );
        cell.blocks = blocks;
        Ok((cell, None))
    }

    /// If `body` realizes to exactly one block (ignoring tags), returns it.
    fn sole_block<'s>(
        &mut self,
        locator: &mut SplitLocator,
        body: &Content,
        styles: StyleChain<'s>,
    ) -> SourceResult<Option<(Packed<BlockElem>, StyleChain<'s>)>> {
        let arenas = Arenas::default();
        let _ = locator;
        let mut probe = typst::introspection::Locator::root().split();
        let (pairs, _) = self.realize_fragment(&mut probe, &arenas, body, styles)?;
        let mut blocks = pairs.iter().filter(|(c, _)| !c.is::<TagElem>());
        match (blocks.next(), blocks.next()) {
            (Some((content, _)), None) => {
                // Styles from the probe realization cannot outlive it, so the
                // block's own styles are re-derived from the cell styles.
                Ok(content.to_packed::<BlockElem>().cloned().map(|block| (block, styles)))
            }
            _ => Ok(None),
        }
    }

    /// Converts a straight line used as a block (e.g. a signature rule).
    fn line(
        &mut self,
        locator: &mut SplitLocator,
        line: &Packed<LineElem>,
        styles: StyleChain,
        width: f64,
    ) -> SourceResult<Elem> {
        let horizontal = line.end.get(styles).is_none() && line.angle.get(styles).to_rad() == 0.0;
        if !horizontal {
            return self.fallback_block(locator, line.pack_ref(), styles, width);
        }
        let length = line.length.get(styles);
        let length = length.abs.resolve(styles).to_pt() + length.rel.get() * width;
        let start = line.start.get(styles);
        let offset = start.x.abs.resolve(styles).to_pt() + start.x.rel.get() * width;
        let stroke = line.stroke.resolve(styles).unwrap_or_default();
        let mut props = ParProps {
            line_exact: Some(super::flow::MIN_SPACER),
            border_top: Some(border(&stroke)),
            mark: RunProps { size: Some(1.0), ..Default::default() },
            ..Default::default()
        };
        match block_align(styles) {
            Align::Right => props.indent_left = (width - length - offset).max(0.0),
            Align::Center => {
                let side = ((width - length) / 2.0).max(0.0);
                props.indent_left = side;
                props.indent_right = side;
            }
            _ => {
                props.indent_left = offset;
                props.indent_right = (width - length - offset).max(0.0);
            }
        }
        let thickness = stroke.thickness.to_pt();
        let par = Paragraph { props, inlines: vec![] };
        Ok(Elem { blocks: vec![Block::Paragraph(par)], top: 0.0, bottom: thickness })
    }
}

/// Renderers draw a row's bottom border below the row. Typst strokes take no
/// space, so report how far the Word table extends past the Typst one.
/// (Exact-height rows are compensated in the writer instead.)
fn drawn_below(row: Option<&Row>) -> f64 {
    match row {
        Some(row) if row.height_exact.is_none() => row
            .cells
            .iter()
            .filter_map(|cell| cell.borders.bottom.map(|b| b.width))
            .fold(0.0, f64::max),
        _ => 0.0,
    }
}

/// Draws the locator slot Typst uses for a cell's manually generated tags.
fn reserve_cell_tag(conv: &mut Converter, split: &mut SplitLocator, body: &Content) {
    let key = if let Some(cell) = body.to_packed::<GridCell>() {
        let mut cell = cell.clone();
        cell.is_repeated.set(false);
        typst::utils::hash128(&cell)
    } else if let Some(cell) = body.to_packed::<TableCell>() {
        let mut cell = cell.clone();
        cell.is_repeated.set(false);
        typst::utils::hash128(&cell)
    } else {
        return;
    };
    let _ = split.next_location(conv.engine, key, body.span());
}

/// Splits a resolved cell body into content, inset and alignment.
fn cell_parts(body: &Content, styles: StyleChain, width: f64) -> (Content, Sides, Smart<Alignment>) {
    let resolve = |inset: Smart<typst::layout::Sides<Option<typst::layout::Rel<typst::layout::Length>>>>| {
        let sides = inset.unwrap_or_default().map(Option::unwrap_or_default);
        let side = |rel: typst::layout::Rel<typst::layout::Length>| {
            rel.abs.resolve(styles).to_pt() + rel.rel.get() * width
        };
        Sides { top: side(sides.top), right: side(sides.right), bottom: side(sides.bottom), left: side(sides.left) }
    };
    if let Some(cell) = body.to_packed::<GridCell>() {
        (cell.body.clone(), resolve(cell.inset.get(styles)), cell.align.get(styles))
    } else if let Some(cell) = body.to_packed::<TableCell>() {
        (cell.body.clone(), resolve(cell.inset.get(styles)), cell.align.get(styles))
    } else {
        (body.clone(), Sides::default(), Smart::Auto)
    }
}

fn valign(align: Smart<Alignment>) -> VAlign {
    match align {
        Smart::Custom(align) => match align.y() {
            Some(VAlignment::Horizon) => VAlign::Center,
            Some(VAlignment::Bottom) => VAlign::Bottom,
            _ => VAlign::Top,
        },
        Smart::Auto => VAlign::Top,
    }
}

fn merge_borders(outer: CellBorders, inner: CellBorders) -> CellBorders {
    CellBorders {
        top: inner.top.or(outer.top),
        right: inner.right.or(outer.right),
        bottom: inner.bottom.or(outer.bottom),
        left: inner.left.or(outer.left),
    }
}

fn fixed_size(sizing: &Sizing, styles: StyleChain) -> Option<f64> {
    match sizing {
        Sizing::Rel(rel) if rel.rel.is_zero() => Some(rel.abs.resolve(styles).to_pt()),
        _ => None,
    }
}

/// Distributes `width` over tracks. Auto tracks share remaining space like
/// `1fr` (Word cannot measure Typst content ahead of time).
pub fn track_widths(tracks: &[Sizing], styles: StyleChain, width: f64) -> Vec<f64> {
    let fixed: Vec<Option<f64>> = tracks
        .iter()
        .map(|t| match t {
            Sizing::Rel(rel) => Some(rel.abs.resolve(styles).to_pt() + rel.rel.get() * width),
            _ => None,
        })
        .collect();
    let used: f64 = fixed.iter().flatten().sum();
    let shares: Vec<f64> = tracks
        .iter()
        .map(|t| match t {
            Sizing::Fr(fr) => fr.get(),
            Sizing::Auto => 1.0,
            Sizing::Rel(_) => 0.0,
        })
        .collect();
    let total_share: f64 = shares.iter().sum();
    let free = (width - used).max(0.0);
    fixed
        .iter()
        .zip(shares)
        .map(|(fixed, share)| match fixed {
            Some(w) => *w,
            None if total_share > 0.0 => free * share / total_share,
            None => 0.0,
        })
        .collect()
}
