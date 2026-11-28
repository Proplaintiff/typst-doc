//! Measures how renderers position a paragraph that follows an exact-height
//! table row.
use typst_docx::model::*;

fn main() {
    let props = RunProps { font: Some("Times New Roman".into()), size: Some(12.0), ..Default::default() };
    let par = |line: f64, before: f64, t: &str| Block::Paragraph(Paragraph {
        props: ParProps { line_exact: Some(line), space_before: before, ..Default::default() },
        inlines: vec![Inline::Text { text: t.into(), props: props.clone() }],
    });
    let border = Some(Border { width: 0.5, color: Rgb::BLACK });
    let table = |h: f64, (t, b): (f64, f64), label: &str| Block::Table(Table {
        columns: vec![200.0],
        align: Align::Left,
        keep_together: true,
        rows: vec![Row {
            height_exact: Some(h),
            cant_split: true,
            cells: vec![Cell { blocks: vec![par(24.0, 0.0, label)], borders: CellBorders { bottom: border, ..Default::default() }, margin: Sides { top: t, bottom: b, left: 5.0, right: 5.0 }, col_span: 1, ..Default::default() }],
            ..Default::default()
        }],
    });
    let doc = Document {
        section: Section {
            page_width: 612.0, page_height: 792.0,
            margin: Sides { top: 100.0, right: 72.0, bottom: 72.0, left: 72.0 },
            ..Default::default()
        },
        body: [(0.0, 0.0), (5.0, 5.0), (2.0, 8.0), (8.0, 2.0), (5.0, 0.0), (0.0, 5.0), (4.6, 5.4)]
            .iter()
            .enumerate()
            .flat_map(|(i, m)| vec![table(60.0, *m, &format!("CELL{i}")), par(12.0, 0.0, &format!("AFTER{i}"))])
            .collect(),
        media: vec![],
    };
    std::fs::write(std::env::args().nth(1).unwrap(), typst_docx::ooxml::write_docx(&doc).unwrap()).unwrap();
}
