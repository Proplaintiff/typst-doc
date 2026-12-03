//! Tables: grid, rows, cells, merges, borders and margins.

use roxmltree::Node;

use super::context::Ctx;
use super::ir::*;
use super::parse::parse_blocks;
use super::styles::{TableProps, parse_border, parse_tblpr};
use super::xml::*;

/// Word's default cell margins: top, right, bottom, left.
const DEFAULT_MARGINS: [f64; 4] = [0.0, 5.4, 0.0, 5.4];

/// A cell as read, before merges are resolved.
struct RawCell {
    cell: Cell,
    col: usize,
    /// `Some(true)` starts a vertical merge, `Some(false)` continues one.
    v_merge: Option<bool>,
    /// Explicit cell borders (top, right, bottom, left); `Some(None)` = none.
    borders: [Option<Option<Stroke>>; 4],
}

/// Widest grid accepted; wider spans are clamped.
const MAX_COLUMNS: usize = 64;

pub fn parse_table(ctx: &mut Ctx, node: Node) -> Table {
    ctx.nested(|ctx| table_inner(ctx, node)).unwrap_or(Table { columns: vec![], rows: vec![], align: Align::Left, indent: 0.0 })
}

fn table_inner(ctx: &mut Ctx, node: Node) -> Table {
    let tblpr = node.child(W, "tblPr");
    let style = tblpr.and_then(|p| p.w_val("tblStyle"));
    let (mut props, spar, srun) = ctx.styles.table_style(style);
    if let Some(tblpr) = tblpr {
        props.overlay(&parse_tblpr(tblpr));
    }
    let align = match tblpr.and_then(|p| p.w_val("jc")) {
        Some("center") => Align::Center,
        Some("right" | "end") => Align::Right,
        _ => Align::Left,
    };
    let indent = tblpr.and_then(|p| p.child(W, "tblInd")).and_then(|n| twips_attr(n, "w")).unwrap_or(0.0);
    let columns: Vec<f64> = node
        .child(W, "tblGrid")
        .map(|g| g.children_named(W, "gridCol").filter_map(|c| twips_attr(c, "w")).collect())
        .unwrap_or_default();

    ctx.table_layers.push((spar, srun));
    let mut raw_rows = Vec::new();
    for tr in rows(node, 0) {
        raw_rows.push(parse_row(ctx, tr, &props));
    }
    ctx.table_layers.pop();

    let row_end = |r: &[RawCell]| r.iter().map(|c| c.col + c.cell.colspan).max().unwrap_or(0);
    let ncols = columns.len().max(raw_rows.iter().map(|(r, _)| row_end(r)).max().unwrap_or(0)).min(MAX_COLUMNS);
    let mut columns = columns;
    columns.truncate(MAX_COLUMNS);
    if columns.len() < ncols {
        columns.resize(ncols, 72.0);
    }
    // Typst fills tables row by row: short rows (gridAfter, missing cells)
    // must be padded or later cells would shift into them.
    for (cells, _) in &mut raw_rows {
        let end = row_end(cells);
        if end < ncols {
            cells.push(empty_cell(end, ncols - end));
        }
        cells.retain(|c| c.col < ncols);
        for c in cells.iter_mut() {
            c.cell.colspan = c.cell.colspan.min(ncols - c.col);
        }
    }
    let rows = resolve(raw_rows, &props, ncols);
    Table { columns, rows, align, indent }
}

/// Rows, looking through content controls and custom XML wrappers.
fn rows<'a, 'i>(node: Node<'a, 'i>, depth: usize) -> Vec<Node<'a, 'i>> {
    let mut out = Vec::new();
    if depth > 8 {
        return out;
    }
    for child in node.elements() {
        if child.is(W, "tr") {
            out.push(child);
        } else if child.is(W, "sdt") {
            if let Some(content) = child.child(W, "sdtContent") {
                out.extend(rows(content, depth + 1));
            }
        } else if child.is(W, "customXml") {
            out.extend(rows(child, depth + 1));
        }
    }
    out
}

fn cells<'a, 'i>(node: Node<'a, 'i>, depth: usize) -> Vec<Node<'a, 'i>> {
    let mut out = Vec::new();
    if depth > 8 {
        return out;
    }
    for child in node.elements() {
        if child.is(W, "tc") {
            out.push(child);
        } else if child.is(W, "sdt") {
            if let Some(content) = child.child(W, "sdtContent") {
                out.extend(cells(content, depth + 1));
            }
        } else if child.is(W, "customXml") {
            out.extend(cells(child, depth + 1));
        }
    }
    out
}

struct RowInfo {
    height: Option<f64>,
    exact: bool,
    header: bool,
}

fn parse_row(ctx: &mut Ctx, tr: Node, props: &TableProps) -> (Vec<RawCell>, RowInfo) {
    let trpr = tr.child(W, "trPr");
    let tr_height = trpr.and_then(|p| p.child(W, "trHeight"));
    let height = tr_height.and_then(|h| twips_attr(h, "val")).filter(|h| *h > 0.0);
    let exact = tr_height.and_then(|h| h.w_attr("hRule")) == Some("exact");
    let header = on_off(trpr.and_then(|p| p.child(W, "tblHeader"))).unwrap_or(false);
    let mut col = trpr
        .and_then(|p| p.w_val("gridBefore"))
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0)
        .min(MAX_COLUMNS);
    let mut out = Vec::new();
    if col > 0 {
        out.push(empty_cell(0, col));
    }
    for tc in cells(tr, 0) {
        let tcpr = tc.child(W, "tcPr");
        let colspan = tcpr
            .and_then(|p| p.w_val("gridSpan"))
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(1)
            .clamp(1, MAX_COLUMNS);
        let v_merge = tcpr.and_then(|p| p.child(W, "vMerge")).map(|m| m.w_attr("val") == Some("restart"));
        let fill = tcpr.and_then(|p| p.child(W, "shd")).and_then(|s| s.w_attr("fill")).and_then(hex_color);
        let valign = match tcpr.and_then(|p| p.w_val("vAlign")) {
            Some("center") => VAlign::Center,
            Some("bottom") => VAlign::Bottom,
            _ => VAlign::Top,
        };
        let mut borders: [Option<Option<Stroke>>; 4] = Default::default();
        if let Some(b) = tcpr.and_then(|p| p.child(W, "tcBorders")) {
            let names = [["top", "top"], ["right", "end"], ["bottom", "bottom"], ["left", "start"]];
            for (slot, pair) in borders.iter_mut().zip(names) {
                if let Some(n) = pair.iter().find_map(|n| b.child(W, n)) {
                    *slot = Some(parse_border(n));
                }
            }
        }
        let mut margins = [0.0; 4];
        for (i, m) in margins.iter_mut().enumerate() {
            *m = props.margins[i].unwrap_or(DEFAULT_MARGINS[i]);
        }
        if let Some(mar) = tcpr.and_then(|p| p.child(W, "tcMar")) {
            let names = [["top", "top"], ["right", "end"], ["bottom", "bottom"], ["left", "start"]];
            for (slot, pair) in margins.iter_mut().zip(names) {
                if let Some(w) = pair.iter().find_map(|n| mar.child(W, n)).and_then(|n| twips_attr(n, "w")) {
                    *slot = w;
                }
            }
        }
        let blocks = parse_blocks(ctx, tc);
        let cell = Cell { blocks, colspan, rowspan: 1, fill, borders: Default::default(), margins, valign, merged: false };
        out.push(RawCell { cell, col, v_merge, borders });
        col += colspan;
    }
    (out, RowInfo { height, exact, header })
}

fn empty_cell(col: usize, colspan: usize) -> RawCell {
    let cell = Cell {
        blocks: Vec::new(),
        colspan,
        rowspan: 1,
        fill: None,
        borders: Default::default(),
        margins: [0.0; 4],
        valign: VAlign::Top,
        merged: false,
    };
    RawCell { cell, col, v_merge: None, borders: [Some(None), Some(None), Some(None), Some(None)] }
}

/// Resolves vertical merges into rowspans and computes each cell's borders.
fn resolve(mut raw: Vec<(Vec<RawCell>, RowInfo)>, props: &TableProps, ncols: usize) -> Vec<Row> {
    let nrows = raw.len();
    // Rowspans: count the continuation cells below each merge start.
    for r in 0..nrows {
        for c in 0..raw[r].0.len() {
            if raw[r].0[c].v_merge != Some(true) {
                continue;
            }
            let col = raw[r].0[c].col;
            let mut span = 1;
            for below in raw.iter_mut().skip(r + 1) {
                match below.0.iter_mut().find(|x| x.col == col) {
                    Some(cell) if cell.v_merge == Some(false) => {
                        cell.cell.merged = true;
                        span += 1;
                    }
                    _ => break,
                }
            }
            raw[r].0[c].cell.rowspan = span;
        }
    }
    // A continuation without a start is an ordinary cell.
    let table = |i: usize| props.borders[i].clone().flatten();
    let mut out = Vec::new();
    for (r, (cells, info)) in raw.into_iter().enumerate() {
        let mut row = Vec::new();
        for raw_cell in cells {
            let RawCell { mut cell, col, borders, .. } = raw_cell;
            let last_row = r + cell.rowspan >= nrows;
            let defaults = [
                if r == 0 { table(0) } else { table(4) },
                if col + cell.colspan >= ncols { table(3) } else { table(5) },
                if last_row { table(2) } else { table(4) },
                if col == 0 { table(1) } else { table(5) },
            ];
            for (i, slot) in cell.borders.iter_mut().enumerate() {
                *slot = match &borders[i] {
                    Some(explicit) => explicit.clone(),
                    None => defaults[i].clone(),
                };
            }
            row.push(cell);
        }
        out.push(Row { cells: row, height: info.height, exact: info.exact, header: info.header });
    }
    out
}
