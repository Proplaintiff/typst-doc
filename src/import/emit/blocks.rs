//! Block-level output: vertical spacing, paragraphs, tables and floats.
//!
//! Word separates paragraphs by the previous paragraph's space after plus
//! the next one's space before, and empty paragraphs take a full line. The
//! writer sets Typst's paragraph spacing to the most common gap and inserts
//! `#v(..)` where a gap differs, so every line keeps its Word position.

use std::fmt::Write;

use super::inline::Line;
use super::syntax::{color, pt, string};
use super::{Look, Writer, indent_args};
use crate::import::ir::*;

/// Vertical state of a container while writing it.
struct Flow {
    /// Fixed space since the bottom of the last written element (empty
    /// paragraphs).
    acc: f64,
    /// Space after of the last paragraph (written or empty). Word documents
    /// separate paragraphs by the larger of space after and space before.
    after: f64,
    /// Nothing written yet in this container (or on this page).
    at_start: bool,
    /// After a page break, the next paragraph's space before is dropped.
    suppress_before: bool,
    /// The scoped set rules currently open: (key, closing text).
    group: Option<(String, &'static str)>,
}

impl Writer<'_> {
    /// Writes block content for a container `width` points wide. `body` is
    /// true for the page body (where page-relative floats can be placed).
    pub fn blocks(&mut self, blocks: &[Blk], width: f64, body: bool) -> String {
        let mut out = String::new();
        let mut flow = Flow { acc: 0.0, after: 0.0, at_start: true, suppress_before: false, group: None };
        for block in blocks {
            match block {
                Blk::Par(par) => self.par_block(&mut out, &mut flow, par, width, body),
                Blk::Table(table) => {
                    close_group(&mut out, &mut flow);
                    self.space(&mut out, &mut flow, 0.0);
                    out.push_str(&self.table(table, width));
                    flow.acc = 0.0;
                    flow.after = 0.0;
                    flow.at_start = false;
                }
                Blk::PageBreak => {
                    close_group(&mut out, &mut flow);
                    out.push_str("#pagebreak()\n\n");
                    flow.acc = 0.0;
                    flow.after = 0.0;
                    flow.at_start = true;
                    flow.suppress_before = true;
                }
                Blk::ColumnBreak => {
                    close_group(&mut out, &mut flow);
                    out.push_str("#colbreak()\n\n");
                    flow.acc = 0.0;
                    flow.after = 0.0;
                    flow.at_start = true;
                }
            }
        }
        close_group(&mut out, &mut flow);
        // In cells, headers and footers the last paragraph's space after
        // (and trailing empty paragraphs) are part of the content's height.
        let trailing = flow.acc + flow.after;
        if !body && trailing > 0.01 && !flow.at_start {
            let _ = writeln!(out, "#v({})\n", pt(trailing));
        }
        out
    }

    /// Emits the spacing before an element with `before` space.
    fn space(&self, out: &mut String, flow: &mut Flow, before: f64) {
        let before = if std::mem::take(&mut flow.suppress_before) { 0.0 } else { before };
        let gap = flow.acc + flow.after.max(before);
        let extra = if flow.at_start { gap } else { gap - self.spacing };
        if extra.abs() > 0.01 && !(flow.at_start && extra < 0.0) {
            let _ = writeln!(out, "#v({})\n", pt(extra));
        }
    }

    fn par_block(&mut self, out: &mut String, flow: &mut Flow, par: &Par, width: f64, body: bool) {
        // Floats anchored in the paragraph are placed before it, relative
        // to its position (or the page), outside any indented group.
        let anchored = floats(&par.inlines);
        if !anchored.is_empty() {
            close_group(out, flow);
        }
        for float in anchored {
            out.push_str(&self.place(float, body));
        }
        let heading = par.heading.filter(|_| body);
        let base = match heading.and_then(|l| self.headings.get(&l)) {
            Some(base) => base.clone(),
            None => self.base.clone(),
        };
        let look = self.look(&par.props, &par.mark);
        let before = par.props.before.unwrap_or(0.0);
        let after = par.props.after.unwrap_or(0.0);
        if par.is_empty() && par.list.is_none() {
            // An empty paragraph is one blank line.
            flow.acc += flow.after.max(before) + look.edges.height;
            flow.after = after;
            return;
        }

        let (key, open, close) = wrapper(&look, &base.look, heading.is_some());
        if flow.group.as_ref().map(|(k, _)| k) != Some(&key) {
            close_group(out, flow);
            if !key.is_empty() {
                out.push_str(&open);
                flow.group = Some((key, close));
            }
        }
        self.space(out, flow, before);

        let line = Line::new(&look, &par.props.tabs, self.default_tab, width);
        let mut text = String::new();
        if let Some(item) = &par.list {
            text.push_str(&self.list_label(item, par, &base.run));
        }
        let rest = self.inlines(&par.inlines, &base.run, &line, text.is_empty() && heading.is_none());
        // Text right after the label's box must not continue its call.
        if !text.is_empty() && rest.starts_with(['.', '(', '[']) {
            text.push(';');
        }
        text.push_str(&rest);
        if !has_text(&par.inlines) && par.list.is_none() {
            // A line without text (only tabs or boxes) still has the height
            // of a text line in Word.
            text.push_str("#sym.zws");
        }
        match heading {
            // Markup headings end at the line end: headings with line
            // breaks use the function.
            Some(level) if text.contains('\n') => {
                let _ = writeln!(out, "#heading(level: {})[{}]\n", level + 1, text.trim_start());
            }
            Some(level) => {
                let _ = writeln!(out, "{} {}\n", "=".repeat(level as usize + 1), text.trim_start());
            }
            None if text.trim().is_empty() => out.push_str("#box()\n\n"),
            None => {
                let _ = writeln!(out, "{text}\n");
            }
        }
        flow.acc = 0.0;
        flow.after = after;
        flow.at_start = false;
    }

    /// The label of a list item, followed by its tab.
    fn list_label(&mut self, item: &ListItem, par: &Par, base: &RunProps) -> String {
        let label = crate::import::numbering::label(item);
        let label = bullet_glyph(&label);
        let props = item.props.clone();
        let inl = [Inl::Text { text: label, props: props.clone() }, Inl::Tab { props }];
        let look = self.look(&par.props, &par.mark);
        let line = Line::new(&look, &par.props.tabs, self.default_tab, 0.0);
        self.inlines(&inl, base, &line, true)
    }

    /// A table.
    pub fn table(&mut self, table: &Table, width: f64) -> String {
        let _ = width;
        let mut args = Vec::new();
        let columns: Vec<String> = table.columns.iter().map(|w| pt(*w)).collect();
        args.push(format!("columns: ({},)", columns.join(", ")));
        let cells: Vec<&Cell> = table.rows.iter().flat_map(|r| &r.cells).filter(|c| !c.merged).collect();
        let uniform_inset = cells.first().map(|c| c.margins).filter(|m| cells.iter().all(|c| c.margins == *m));
        let uniform_stroke = cells
            .first()
            .and_then(|c| c.borders[0].clone())
            .filter(|s| cells.iter().all(|c| c.borders.iter().all(|b| b.as_ref() == Some(s))));
        match &uniform_stroke {
            Some(stroke) => args.push(format!("stroke: {}", stroke_value(stroke))),
            None => args.push("stroke: none".into()),
        }
        if let Some(m) = uniform_inset {
            args.push(format!("inset: {}", inset_value(m)));
        }
        // Typst rows are automatic or fixed. A minimum height becomes a
        // fixed one when the content (roughly estimated) fits.
        let rows: Vec<String> = table
            .rows
            .iter()
            .map(|row| match row.height {
                Some(h) if row.exact || self.row_content_height(row, &table.columns) < h - 0.5 => pt(h),
                _ => "auto".into(),
            })
            .collect();
        if rows.iter().any(|r| r != "auto") {
            args.push(format!("rows: ({},)", rows.join(", ")));
        }
        let mut out = String::new();
        let _ = writeln!(out, "#table(");
        for arg in args {
            let _ = writeln!(out, "  {arg},");
        }
        for row in &table.rows {
            let mut col = 0;
            for cell in &row.cells {
                let first = col;
                col += cell.colspan;
                if cell.merged {
                    continue;
                }
                let cell_width: f64 = table.columns.iter().skip(first).take(cell.colspan).sum::<f64>().max(1.0)
                    - cell.margins[1]
                    - cell.margins[3];
                let body = self.blocks(&cell.blocks, cell_width, false);
                let mut cargs = Vec::new();
                if cell.colspan > 1 {
                    cargs.push(format!("colspan: {}", cell.colspan));
                }
                if cell.rowspan > 1 {
                    cargs.push(format!("rowspan: {}", cell.rowspan));
                }
                if uniform_stroke.is_none() {
                    let sides = ["top", "right", "bottom", "left"];
                    let strokes: Vec<String> = cell
                        .borders
                        .iter()
                        .zip(sides)
                        .filter_map(|(b, side)| b.as_ref().map(|s| format!("{side}: {}", stroke_value(s))))
                        .collect();
                    if !strokes.is_empty() {
                        cargs.push(format!("stroke: ({})", strokes.join(", ")));
                    }
                }
                if uniform_inset.is_none() {
                    cargs.push(format!("inset: {}", inset_value(cell.margins)));
                }
                if let Some(fill) = &cell.fill {
                    cargs.push(format!("fill: {}", color(fill)));
                }
                match cell.valign {
                    VAlign::Center => cargs.push("align: horizon".into()),
                    VAlign::Bottom => cargs.push("align: bottom".into()),
                    VAlign::Top => {}
                }
                let content = format!("[\n{}]", indent(&body));
                if cargs.is_empty() {
                    let _ = writeln!(out, "  {content},");
                } else {
                    let _ = writeln!(out, "  table.cell({}){content},", cargs.join(", "));
                }
            }
        }
        out.push_str(")\n\n");
        match table.align {
            // `align` would also align the cells' text: reset it inside.
            Align::Center => format!("#align(center)[\n{}]\n\n", out.replacen("#table(\n", "#table(\n  align: left,\n", 1)),
            Align::Right => format!("#align(right)[\n{}]\n\n", out.replacen("#table(\n", "#table(\n  align: left,\n", 1)),
            _ if table.indent.abs() > 0.01 => format!("#pad(left: {})[\n{out}]\n\n", pt(table.indent)),
            _ => out,
        }
    }

    /// A rough height of a row's tallest cell, counting lines only.
    fn row_content_height(&self, row: &Row, columns: &[f64]) -> f64 {
        let mut col = 0;
        let mut tallest: f64 = 0.0;
        for cell in &row.cells {
            let width: f64 = columns.iter().skip(col).take(cell.colspan).sum::<f64>() - cell.margins[1] - cell.margins[3];
            col += cell.colspan;
            let mut height = cell.margins[0] + cell.margins[2];
            let mut after: f64 = 0.0;
            for block in &cell.blocks {
                match block {
                    Blk::Par(par) => {
                        let look = self.look(&par.props, &par.mark);
                        let lines = estimate_lines(par, width.max(1.0));
                        height += after.max(par.props.before.unwrap_or(0.0)) + lines * look.edges.height;
                        after = par.props.after.unwrap_or(0.0);
                    }
                    Blk::Table(t) => height += t.rows.iter().map(|r| r.height.unwrap_or(14.0)).sum::<f64>(),
                    _ => {}
                }
            }
            tallest = tallest.max(height + after);
        }
        tallest
    }

    /// A floating element as a `place` call. In the page body, page- and
    /// margin-relative positions are converted to the content area.
    pub fn place(&mut self, float: &Float, body: bool) -> String {
        let (x, y) = self.float_origin(float, body);
        let content = self.float_content(float);
        match y {
            Some(dy) => format!("#place(top + left, dx: {}, dy: {}, {content})\n", pt(x), pt(dy)),
            None => format!("#place(left, dx: {}, dy: {}, {content})\n", pt(x), pt(float.y.offset)),
        }
    }

    /// Position of a float relative to the content area. `None` for y means
    /// relative to the current flow position.
    fn float_origin(&self, float: &Float, body: bool) -> (f64, Option<f64>) {
        let page = &self.page;
        let content_w = page.width - page.left - page.right;
        let content_h = page.height - page.top - page.bottom;
        let x = match (&float.x.align, float.x.from) {
            (Some(a), Rel::Page) => align_offset(a, page.width, float.width) - page.left,
            (Some(a), _) => align_offset(a, content_w, float.width),
            (None, Rel::Page) if body => float.x.offset - page.left,
            (None, _) => float.x.offset,
        };
        let y = match (&float.y.align, float.y.from) {
            (Some(a), Rel::Page) => Some(align_offset(a, page.height, float.height) - page.top),
            (Some(a), Rel::Margin) => Some(align_offset(a, content_h, float.height)),
            (None, Rel::Page) if body => Some(float.y.offset - page.top),
            (None, Rel::Margin) if body => Some(float.y.offset),
            _ => None,
        };
        (x, y)
    }

    /// The content of a float, as a Typst expression.
    pub fn float_content(&mut self, float: &Float) -> String {
        match &float.kind {
            FloatKind::Image(image) => image_expr(image),
            FloatKind::Line { dx, dy, stroke } => {
                let sx = if *dx < 0.0 { -dx } else { 0.0 };
                let sy = if *dy < 0.0 { -dy } else { 0.0 };
                format!(
                    "line(start: ({}, {}), end: ({}, {}), stroke: {})",
                    pt(sx), pt(sy), pt(sx + dx), pt(sy + dy), stroke_value(stroke)
                )
            }
            FloatKind::Rect { fill, stroke } => {
                let mut args = vec![format!("width: {}", pt(float.width)), format!("height: {}", pt(float.height))];
                if let Some(fill) = fill {
                    args.push(format!("fill: {}", color(fill)));
                }
                args.push(format!("stroke: {}", stroke.as_ref().map_or("none".into(), stroke_value)));
                format!("rect({})", args.join(", "))
            }
            FloatKind::TextBox { blocks, inset, fill, stroke } => {
                let inner = (float.width - inset[1] - inset[3]).max(1.0);
                let body = self.blocks(blocks, inner, false);
                let mut args = vec![
                    format!("width: {}", pt(float.width)),
                    format!("height: {}", pt(float.height)),
                    format!("inset: {}", inset_value(*inset)),
                ];
                if let Some(fill) = fill {
                    args.push(format!("fill: {}", color(fill)));
                }
                if let Some(stroke) = stroke {
                    args.push(format!("stroke: {}", stroke_value(stroke)));
                }
                format!("block({})[\n{}]", args.join(", "), indent(&body))
            }
            FloatKind::Group(children) => {
                let mut out = format!("box(width: {}, height: {})[\n", pt(float.width), pt(float.height));
                for child in children {
                    let content = self.float_content(child);
                    let _ = writeln!(
                        out,
                        "  #place(top + left, dx: {}, dy: {}, {content})",
                        pt(child.x.offset),
                        pt(child.y.offset)
                    );
                }
                out.push(']');
                out
            }
        }
    }
}

/// The wrapper for a paragraph whose look differs from `base`: a key that
/// groups identical wrappers, and the opening and closing source.
fn wrapper(look: &Look, base: &Look, heading: bool) -> (String, String, &'static str) {
    let mut rules = Vec::new();
    if !heading && look.align != base.align {
        match look.align {
            Align::Justify => rules.push("#set par(justify: true)".to_string()),
            other => {
                if base.align == Align::Justify {
                    rules.push("#set par(justify: false)".into());
                }
                let a = match other {
                    Align::Center => "center",
                    Align::Right => "right",
                    _ => "left",
                };
                rules.push(format!("#set align({a})"));
            }
        }
    }
    if look.first != base.first && !heading {
        rules.push(format!("#set par({})", indent_args(look).join(", ")));
    }
    if (look.edges.top != base.edges.top || look.edges.bottom != base.edges.bottom) && !heading {
        rules.push(format!("#set text(top-edge: {}, bottom-edge: {})", look.edges.top, look.edges.bottom));
    }
    // Word indents are measured to the first line for positive first-line
    // indents and to the following lines for hanging ones.
    let left = look.left + look.first.min(0.0) - (base.left + base.first.min(0.0));
    let right = look.right - base.right;
    let mut open = String::new();
    let mut close = "]\n\n";
    let pad = left.abs() > 0.01 || right.abs() > 0.01;
    let border = look.border_top.is_some() || look.border_bottom.is_some();
    if pad {
        let _ = writeln!(open, "#pad(left: {}, right: {})[", pt(left), pt(right));
    }
    if border {
        let strokes: Vec<String> = [("top", &look.border_top), ("bottom", &look.border_bottom)]
            .into_iter()
            .filter_map(|(side, s)| s.as_ref().map(|s| format!("{side}: {}", stroke_value(s))))
            .collect();
        let _ = writeln!(open, "#block(width: 100%, stroke: ({}), inset: (bottom: 1pt))[", strokes.join(", "));
        close = if pad { "]]\n\n" } else { "]\n\n" };
    }
    if !pad && !border && !rules.is_empty() {
        open.push_str("#[\n");
    }
    for rule in &rules {
        open.push_str(rule);
        open.push('\n');
    }
    if open.is_empty() {
        return (String::new(), String::new(), "");
    }
    (open.clone(), open, close)
}

fn close_group(out: &mut String, flow: &mut Flow) {
    if let Some((_, close)) = flow.group.take() {
        while out.ends_with("\n\n") {
            out.pop();
        }
        out.push('\n');
        out.push_str(close);
    }
}

/// Whether inline content contains visible text.
fn has_text(inlines: &[Inl]) -> bool {
    inlines.iter().any(|i| match i {
        Inl::Text { text, .. } => !text.trim().is_empty(),
        Inl::Field { .. } => true,
        Inl::Link { inlines, .. } => has_text(inlines),
        _ => false,
    })
}

/// Floats among a paragraph's inlines (including inside links).
fn floats(inlines: &[Inl]) -> Vec<&Float> {
    let mut out = Vec::new();
    for inline in inlines {
        match inline {
            Inl::Float(float) => out.push(float),
            Inl::Link { inlines, .. } => out.extend(floats(inlines)),
            _ => {}
        }
    }
    out
}

/// The number of lines a paragraph needs at `width`, roughly.
fn estimate_lines(par: &Par, width: f64) -> f64 {
    let mut lines = 1.0;
    let mut current = 0.0;
    for inline in &par.inlines {
        match inline {
            Inl::Break => {
                lines += 1.0;
                current = 0.0;
            }
            Inl::Text { text, props } => {
                current += text.chars().count() as f64 * props.size_pt() * 0.5;
                if current > width {
                    let extra = (current / width).floor();
                    lines += extra;
                    current -= extra * width;
                }
            }
            _ => {}
        }
    }
    lines
}

/// Offset of an aligned box of `size` within `extent`.
fn align_offset(align: &str, extent: f64, size: f64) -> f64 {
    match align {
        "center" => (extent - size) / 2.0,
        "right" | "bottom" => extent - size,
        _ => 0.0,
    }
}

pub fn stroke_value(stroke: &Stroke) -> String {
    match &stroke.color {
        Some(c) if c != "000000" => format!("{} + {}", pt(stroke.width), color(c)),
        _ => pt(stroke.width),
    }
}

fn inset_value(m: [f64; 4]) -> String {
    if m.iter().all(|v| (v - m[0]).abs() < 0.001) {
        return pt(m[0]);
    }
    if (m[0] - m[2]).abs() < 0.001 && (m[1] - m[3]).abs() < 0.001 {
        return format!("(x: {}, y: {})", pt(m[1]), pt(m[0]));
    }
    format!("(top: {}, right: {}, bottom: {}, left: {})", pt(m[0]), pt(m[1]), pt(m[2]), pt(m[3]))
}

pub fn image_expr(image: &Image) -> String {
    match &image.path {
        Some(path) => format!("image({}, width: {}, height: {})", string(path), pt(image.width), pt(image.height)),
        None => format!(
            "rect(width: {}, height: {}, stroke: 0.5pt + gray)[unsupported image]",
            pt(image.width),
            pt(image.height)
        ),
    }
}

/// Indents nested source by two spaces (blank lines stay empty).
fn indent(source: &str) -> String {
    let mut out = String::new();
    for line in source.trim_end().lines() {
        if !line.is_empty() {
            out.push_str("  ");
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

/// Word bullets are often private-use Symbol/Wingdings characters.
fn bullet_glyph(label: &str) -> String {
    label
        .chars()
        .map(|c| match c as u32 {
            0xF0B7 | 0xB7 => '•',
            0xF0A7 => '▪',
            0xF0D8 => '➢',
            0xF0FC => '✓',
            0xF06F => '◦',
            _ if label == "o" => '◦',
            _ => c,
        })
        .collect()
}
