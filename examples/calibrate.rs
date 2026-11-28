//! Writes a document for measuring where renderers place baselines in
//! exact-height lines. Render it to PDF and compare positions.
use typst_docx::model::*;

fn main() {
    let props = RunProps { font: Some("Times New Roman".into()), size: Some(12.0), ..Default::default() };
    let text = |t: &str| Inline::Text { text: t.into(), props: props.clone() };
    let par = |line: f64, t: &str| Block::Paragraph(Paragraph {
        props: ParProps { line_exact: Some(line), ..Default::default() },
        inlines: vec![text(t)],
    });
    let doc = Document {
        section: Section {
            page_width: 612.0, page_height: 792.0,
            margin: Sides { top: 100.0, right: 72.0, bottom: 72.0, left: 72.0 },
            header_distance: 0.0, footer_distance: 0.0,
            furniture: vec![Drawing::TextBox { x: 300.0, y: 100.0, width: 50.0, height: 24.0, line_exact: 24.0, inlines: vec![text("BOX24")] },
                            Drawing::TextBox { x: 400.0, y: 100.0, width: 50.0, height: 12.0, line_exact: 12.0, inlines: vec![text("BOX12")] },
                            Drawing::TextBox { x: 450.0, y: 100.0, width: 50.0, height: 40.0, line_exact: 40.0, inlines: vec![text("BOX40")] }],
            first_page_furniture: None,
        },
        body: [6.0, 8.0, 9.0, 10.0, 10.9, 12.0, 13.28, 16.0, 24.0, 40.0].iter().map(|l| par(*l, &format!("PAR{l}"))).collect(),
        media: vec![],
    };
    std::fs::write(std::env::args().nth(1).unwrap(), typst_docx::ooxml::write_docx(&doc).unwrap()).unwrap();
}
