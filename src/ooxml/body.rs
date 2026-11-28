//! Serialization of paragraphs, runs and tables.

use std::fmt::Write;

use super::Ctx;
use super::drawing::{write_anchor, write_inline_picture};
use super::xml::esc;
use crate::model::*;
use crate::units::{eighths, half_points, twips};

pub fn write_blocks(ctx: &mut Ctx, out: &mut String, blocks: &[Block]) {
    for block in blocks {
        match block {
            Block::Paragraph(par) => write_paragraph(ctx, out, par),
            Block::Table(table) => write_table(ctx, out, table),
        }
    }
}

pub fn write_paragraph(ctx: &mut Ctx, out: &mut String, par: &Paragraph) {
    out.push_str("<w:p>");
    write_par_props(out, &par.props);
    for inline in &par.inlines {
        write_inline(ctx, out, inline);
    }
    out.push_str("</w:p>");
}

fn write_par_props(out: &mut String, p: &ParProps) {
    out.push_str("<w:pPr>");
    if p.keep_next {
        out.push_str("<w:keepNext/>");
    }
    if p.keep_lines {
        out.push_str("<w:keepLines/>");
    }
    if p.page_break_before {
        out.push_str("<w:pageBreakBefore/>");
    }
    if let Some(border) = p.border_top {
        let _ = write!(
            out,
            r#"<w:pBdr><w:top w:val="single" w:sz="{}" w:space="0" w:color="{}"/></w:pBdr>"#,
            eighths(border.width),
            border.color.hex()
        );
    }
    if !p.right_tabs.is_empty() {
        out.push_str("<w:tabs>");
        for pos in &p.right_tabs {
            let _ = write!(out, r#"<w:tab w:val="right" w:pos="{}"/>"#, twips(*pos));
        }
        out.push_str("</w:tabs>");
    }
    let _ = write!(
        out,
        r#"<w:spacing w:before="{}" w:after="{}""#,
        twips(p.space_before.max(0.0)),
        twips(p.space_after.max(0.0))
    );
    match p.line_exact {
        Some(line) => {
            let _ = write!(out, r#" w:line="{}" w:lineRule="exact"/>"#, twips(line).max(1));
        }
        None => out.push_str(r#" w:line="240" w:lineRule="auto"/>"#),
    }
    let first = if p.indent_first >= 0.0 {
        format!(r#"w:firstLine="{}""#, twips(p.indent_first))
    } else {
        format!(r#"w:hanging="{}""#, twips(-p.indent_first))
    };
    let _ = write!(
        out,
        r#"<w:ind w:left="{}" w:right="{}" {first}/>"#,
        twips(p.indent_left),
        twips(p.indent_right)
    );
    let jc = match p.align {
        Align::Left => "left",
        Align::Center => "center",
        Align::Right => "right",
        Align::Justify => "both",
    };
    let _ = write!(out, r#"<w:jc w:val="{jc}"/>"#);
    if let Some(level) = p.outline_level {
        let _ = write!(out, r#"<w:outlineLvl w:val="{level}"/>"#);
    }
    write_run_props(out, &p.mark);
    out.push_str("</w:pPr>");
}

pub fn write_run_props(out: &mut String, p: &RunProps) {
    out.push_str("<w:rPr>");
    if let Some(font) = &p.font {
        let f = esc(font);
        let _ = write!(
            out,
            r#"<w:rFonts w:ascii="{f}" w:hAnsi="{f}" w:eastAsia="{f}" w:cs="{f}"/>"#
        );
    }
    if p.bold {
        out.push_str("<w:b/><w:bCs/>");
    }
    if p.italic {
        out.push_str("<w:i/><w:iCs/>");
    }
    if p.strike {
        out.push_str("<w:strike/>");
    }
    if let Some(color) = p.color {
        let _ = write!(out, r#"<w:color w:val="{}"/>"#, color.hex());
    }
    if let Some(spacing) = p.spacing {
        let _ = write!(out, r#"<w:spacing w:val="{}"/>"#, twips(spacing));
    }
    if let Some(raise) = p.raise {
        let _ = write!(out, r#"<w:position w:val="{}"/>"#, half_points(raise));
    }
    if let Some(size) = p.size {
        let hp = half_points(size).max(1);
        let _ = write!(out, r#"<w:sz w:val="{hp}"/><w:szCs w:val="{hp}"/>"#);
    }
    if p.underline {
        out.push_str(r#"<w:u w:val="single"/>"#);
    }
    if let Some(va) = p.vert_align {
        let val = match va {
            VertAlign::Superscript => "superscript",
            VertAlign::Subscript => "subscript",
        };
        let _ = write!(out, r#"<w:vertAlign w:val="{val}"/>"#);
    }
    out.push_str("</w:rPr>");
}

pub fn write_inline(ctx: &mut Ctx, out: &mut String, inline: &Inline) {
    match inline {
        Inline::Text { text, props } => {
            out.push_str("<w:r>");
            write_run_props(out, props);
            let _ = write!(out, r#"<w:t xml:space="preserve">{}</w:t></w:r>"#, esc(text));
        }
        Inline::Break => out.push_str("<w:r><w:br/></w:r>"),
        Inline::Tab { props } => {
            out.push_str("<w:r>");
            write_run_props(out, props);
            out.push_str("<w:tab/></w:r>");
        }
        Inline::Field { instr, shown, props } => write_field(out, instr, shown, props),
        Inline::Picture(picture) => {
            out.push_str("<w:r>");
            write_inline_picture(ctx, out, picture);
            out.push_str("</w:r>");
        }
        Inline::Drawing(drawing) => {
            out.push_str("<w:r>");
            write_anchor(ctx, out, drawing, false);
            out.push_str("</w:r>");
        }
    }
}

fn write_field(out: &mut String, instr: &str, shown: &str, props: &RunProps) {
    let mut run = |body: &str| {
        out.push_str("<w:r>");
        write_run_props(out, props);
        out.push_str(body);
        out.push_str("</w:r>");
    };
    run(r#"<w:fldChar w:fldCharType="begin"/>"#);
    run(&format!(r#"<w:instrText xml:space="preserve"> {} </w:instrText>"#, esc(instr)));
    run(r#"<w:fldChar w:fldCharType="separate"/>"#);
    run(&format!(r#"<w:t xml:space="preserve">{}</w:t>"#, esc(shown)));
    run(r#"<w:fldChar w:fldCharType="end"/>"#);
}

fn write_table(ctx: &mut Ctx, out: &mut String, table: &Table) {
    let width: f64 = table.columns.iter().sum();
    let jc = match table.align {
        Align::Center => "center",
        Align::Right => "right",
        _ => "left",
    };
    let _ = write!(
        out,
        concat!(
            r#"<w:tbl><w:tblPr><w:tblW w:w="{}" w:type="dxa"/><w:jc w:val="{}"/>"#,
            r#"<w:tblLayout w:type="fixed"/>"#,
            r#"<w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="0" w:type="dxa"/>"#,
            r#"<w:bottom w:w="0" w:type="dxa"/><w:right w:w="0" w:type="dxa"/></w:tblCellMar>"#,
            r#"<w:tblLook w:val="0000"/></w:tblPr><w:tblGrid>"#
        ),
        twips(width),
        jc
    );
    for col in &table.columns {
        let _ = write!(out, r#"<w:gridCol w:w="{}"/>"#, twips(*col));
    }
    out.push_str("</w:tblGrid>");
    for row in &table.rows {
        write_row(ctx, out, table, row);
    }
    out.push_str("</w:tbl>");
}

fn write_row(ctx: &mut Ctx, out: &mut String, table: &Table, row: &Row) {
    out.push_str("<w:tr><w:trPr>");
    if row.cant_split || table.keep_together {
        out.push_str("<w:cantSplit/>");
    }
    // Renderers add the bottom cell margin and bottom border below a row's
    // nominal height, so subtract them to keep the model's total height.
    let below = row
        .cells
        .iter()
        .map(|c| c.margin.bottom + c.borders.bottom.map_or(0.0, |b| b.width))
        .fold(0.0, f64::max);
    if let Some(h) = row.height_exact {
        let _ = write!(out, r#"<w:trHeight w:val="{}" w:hRule="exact"/>"#, twips((h - below).max(0.05)));
    } else if let Some(h) = row.height_min {
        let _ = write!(out, r#"<w:trHeight w:val="{}" w:hRule="atLeast"/>"#, twips((h - below).max(0.05)));
    }
    out.push_str("</w:trPr>");
    let mut col = 0;
    for cell in &row.cells {
        let span = cell.col_span.max(1);
        let width: f64 = table.columns.iter().skip(col).take(span).sum();
        col += span;
        write_cell(ctx, out, cell, width, span);
    }
    out.push_str("</w:tr>");
}

fn write_cell(ctx: &mut Ctx, out: &mut String, cell: &Cell, width: f64, span: usize) {
    let _ = write!(out, r#"<w:tc><w:tcPr><w:tcW w:w="{}" w:type="dxa"/>"#, twips(width));
    if span > 1 {
        let _ = write!(out, r#"<w:gridSpan w:val="{span}"/>"#);
    }
    match cell.v_merge {
        Some(VMerge::Restart) => out.push_str(r#"<w:vMerge w:val="restart"/>"#),
        Some(VMerge::Continue) => out.push_str("<w:vMerge/>"),
        None => {}
    }
    out.push_str("<w:tcBorders>");
    let b = &cell.borders;
    for (name, border) in [("top", b.top), ("left", b.left), ("bottom", b.bottom), ("right", b.right)] {
        match border {
            Some(border) => {
                let _ = write!(
                    out,
                    r#"<w:{name} w:val="single" w:sz="{}" w:space="0" w:color="{}"/>"#,
                    eighths(border.width),
                    border.color.hex()
                );
            }
            None => {
                let _ = write!(out, r#"<w:{name} w:val="nil"/>"#);
            }
        }
    }
    out.push_str("</w:tcBorders>");
    if let Some(fill) = cell.fill {
        let _ = write!(out, r#"<w:shd w:val="clear" w:color="auto" w:fill="{}"/>"#, fill.hex());
    }
    let m = cell.margin;
    let _ = write!(
        out,
        concat!(
            r#"<w:tcMar><w:top w:w="{}" w:type="dxa"/><w:left w:w="{}" w:type="dxa"/>"#,
            r#"<w:bottom w:w="{}" w:type="dxa"/><w:right w:w="{}" w:type="dxa"/></w:tcMar>"#
        ),
        twips(m.top),
        twips(m.left),
        twips(m.bottom),
        twips(m.right)
    );
    let valign = match cell.valign {
        VAlign::Top => "top",
        VAlign::Center => "center",
        VAlign::Bottom => "bottom",
    };
    let _ = write!(out, r#"<w:vAlign w:val="{valign}"/></w:tcPr>"#);
    if cell.blocks.is_empty() {
        // Every cell needs at least one paragraph.
        out.push_str(r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="20" w:lineRule="exact"/></w:pPr></w:p>"#);
    } else {
        write_blocks(ctx, out, &cell.blocks);
        // A cell ending in a table needs a trailing paragraph.
        if matches!(cell.blocks.last(), Some(Block::Table(_))) {
            out.push_str(r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="20" w:lineRule="exact"/></w:pPr></w:p>"#);
        }
    }
    out.push_str("</w:tc>");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(blocks: &[Block]) -> String {
        let mut ctx = Ctx::default();
        let mut out = String::new();
        write_blocks(&mut ctx, &mut out, blocks);
        out
    }

    #[test]
    fn writes_exact_line_spacing_and_alignment() {
        let par = Paragraph {
            props: ParProps {
                align: Align::Center,
                line_exact: Some(24.0),
                space_before: 6.0,
                ..Default::default()
            },
            inlines: vec![Inline::Text { text: "A & B".into(), props: RunProps::default() }],
        };
        let xml = render(&[Block::Paragraph(par)]);
        assert!(xml.contains(r#"w:before="120""#));
        assert!(xml.contains(r#"w:line="480" w:lineRule="exact""#));
        assert!(xml.contains(r#"<w:jc w:val="center"/>"#));
        assert!(xml.contains("A &amp; B"));
    }

    #[test]
    fn writes_bold_italic_sized_runs() {
        let props = RunProps {
            font: Some("Times New Roman".into()),
            size: Some(12.0),
            bold: true,
            italic: true,
            ..Default::default()
        };
        let mut out = String::new();
        write_run_props(&mut out, &props);
        assert!(out.contains(r#"w:ascii="Times New Roman""#));
        assert!(out.contains("<w:b/>"));
        assert!(out.contains("<w:i/>"));
        assert!(out.contains(r#"<w:sz w:val="24"/>"#));
    }

    #[test]
    fn writes_page_field() {
        let mut ctx = Ctx::default();
        let mut out = String::new();
        write_inline(
            &mut ctx,
            &mut out,
            &Inline::Field { instr: "PAGE".into(), shown: "1".into(), props: RunProps::default() },
        );
        assert!(out.contains(r#"w:fldCharType="begin""#));
        assert!(out.contains("> PAGE <"));
        assert!(out.contains(r#"w:fldCharType="end""#));
    }

    #[test]
    fn writes_table_with_exact_rows_and_partial_borders() {
        let border = Border { width: 0.5, color: Rgb::BLACK };
        let table = Table {
            columns: vec![100.0, 100.0],
            align: Align::Left,
            keep_together: true,
            rows: vec![Row {
                height_exact: Some(192.0),
                cells: vec![
                    Cell {
                        borders: CellBorders { right: Some(border), ..Default::default() },
                        ..Default::default()
                    },
                    Cell::default(),
                ],
                ..Default::default()
            }],
        };
        let xml = render(&[Block::Table(table)]);
        assert!(xml.contains(r#"<w:trHeight w:val="3840" w:hRule="exact"/>"#));
        assert!(xml.contains(r#"<w:right w:val="single" w:sz="4""#));
        assert!(xml.contains(r#"<w:top w:val="nil"/>"#));
        assert!(xml.contains("<w:cantSplit/>"));
        assert_eq!(xml.matches("<w:tc>").count(), 2);
    }
}
