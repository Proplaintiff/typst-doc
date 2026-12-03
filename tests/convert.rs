//! End-to-end conversion tests on the pleading fixtures.
//!
//! These compile real Typst documents and inspect the resulting model and
//! package. Pixel-level alignment against Typst's PDF is checked by
//! `tests/tools/compare.py` (needs LibreOffice), see the README.

use std::io::Read;
use std::path::Path;

use typst_docx::model::{Block, Drawing, Inline};
use typst_docx::world::WorldOptions;
use typst_docx::{DocxDocument, compile_file};

fn compile(name: &str) -> DocxDocument {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name);
    let compiled = compile_file(&path, &WorldOptions::default()).expect("world");
    match compiled.document {
        Ok(doc) => doc,
        Err(errors) => panic!("compilation failed: {:?}", errors.iter().map(|e| &e.message).collect::<Vec<_>>()),
    }
}

fn text_boxes(drawings: &[Drawing]) -> Vec<String> {
    drawings
        .iter()
        .filter_map(|d| match d {
            Drawing::TextBox { inlines, .. } => Some(
                inlines
                    .iter()
                    .map(|i| match i {
                        Inline::Text { text, .. } => text.clone(),
                        Inline::Field { instr, .. } => format!("{{{instr}}}"),
                        _ => String::new(),
                    })
                    .collect(),
            ),
            _ => None,
        })
        .collect()
}

fn zip_part(bytes: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut out = String::new();
    zip.by_name(name).unwrap().read_to_string(&mut out).unwrap();
    out
}

#[test]
fn california_pleading_page_setup_matches_typst() {
    let doc = compile("california-pleading.typ");
    let s = &doc.model.section;
    let close = |a: f64, b: f64| (a - b).abs() < 1e-6;
    assert!(close(s.page_width, 612.0) && close(s.page_height, 792.0));
    assert!(close(s.margin.left, 90.0));
    assert!((s.margin.right - 39.6).abs() < 1e-9);
    assert!(close(s.margin.bottom, 48.0));
    // The top margin is pulled up slightly so baselines land where Typst's do.
    assert!(s.margin.top <= 72.0 && s.margin.top > 70.0, "top {}", s.margin.top);
}

#[test]
fn california_pleading_furniture_has_rules_numbers_and_page_field() {
    let doc = compile("california-pleading.typ");
    let furniture = &doc.model.section.furniture;
    let lines = furniture.iter().filter(|d| matches!(d, Drawing::Line { .. })).count();
    // Three vertical rules in the background plus the footer rule.
    assert_eq!(lines, 4);
    let texts = text_boxes(furniture);
    for n in 1..=28 {
        assert!(texts.contains(&n.to_string()), "missing line number {n}");
    }
    assert!(texts.contains(&"{PAGE}".to_string()), "page number should be a field: {texts:?}");
    assert!(texts.iter().any(|t| t.contains("INSERT DOCUMENT TITLE")));
    assert!(doc.model.section.first_page_furniture.is_none());
}

#[test]
fn california_pleading_caption_is_a_two_column_table() {
    let doc = compile("california-pleading.typ");
    let table = doc
        .model
        .body
        .iter()
        .find_map(|b| match b {
            Block::Table(t) => Some(t),
            _ => None,
        })
        .expect("caption table");
    assert_eq!(table.columns.len(), 2, "zero-width gutter must be dropped");
    assert!((table.columns[0] - table.columns[1]).abs() < 1e-6);
    assert_eq!(table.rows.len(), 1);
    assert_eq!(table.rows[0].height_exact, Some(192.0));
    let left = &table.rows[0].cells[0];
    assert!(left.borders.right.is_some() && left.borders.bottom.is_some());
    assert!(left.borders.top.is_none() && left.borders.left.is_none());
}

#[test]
fn grid_pleading_uses_exact_24pt_lines() {
    let doc = compile("grid-pleading.typ");
    let pitches: Vec<f64> = doc
        .model
        .body
        .iter()
        .filter_map(|b| match b {
            Block::Paragraph(p) if !p.inlines.is_empty() => p.props.line_exact,
            _ => None,
        })
        .collect();
    let on_grid = pitches.iter().filter(|p| (**p - 24.0).abs() < 1e-6).count();
    assert!(on_grid >= 8, "expected double-spaced body lines, got {pitches:?}");
}

#[test]
fn grid_pleading_has_page_fields_lists_and_page_break() {
    let doc = compile("grid-pleading.typ");
    let texts = text_boxes(&doc.model.section.furniture);
    assert!(
        texts.iter().any(|t| t.starts_with("Page {PAGE}")),
        "footer page number should be a field: {texts:?}"
    );
    let paragraphs: Vec<&typst_docx::model::Paragraph> = doc
        .model
        .body
        .iter()
        .filter_map(|b| match b {
            Block::Paragraph(p) => Some(p),
            _ => None,
        })
        .collect();
    let numbered = paragraphs
        .iter()
        .filter(|p| matches!(p.inlines.first(), Some(Inline::Text { text, .. }) if text == "1." || text == "2." || text == "3."))
        .count();
    assert_eq!(numbered, 3);
    assert!(paragraphs.iter().any(|p| p.props.page_break_before));
    assert!(paragraphs.iter().filter(|p| p.props.outline_level == Some(0)).count() >= 4);
}

#[test]
fn package_is_a_valid_zip_with_header_and_document() {
    let doc = compile("grid-pleading.typ");
    let bytes = typst_docx::ooxml::write_docx(&doc.model).unwrap();
    let document = zip_part(&bytes, "word/document.xml");
    let header = zip_part(&bytes, "word/header1.xml");
    assert!(document.contains("PLAINTIFF"));
    assert!(document.contains(r#"<w:headerReference w:type="default" r:id="rIdHeader1"/>"#));
    assert!(header.contains("wps:wsp"));
    assert!(header.contains("> PAGE <"));
}

/// Compiles inline Typst source written to a temporary file.
fn compile_source(source: &str) -> DocxDocument {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("main.typ");
    std::fs::write(&path, source).unwrap();
    let compiled = compile_file(&path, &WorldOptions::default()).expect("world");
    match compiled.document {
        Ok(doc) => doc,
        Err(errors) => panic!("compilation failed: {:?}", errors.iter().map(|e| &e.message).collect::<Vec<_>>()),
    }
}

fn all_text(blocks: &[Block]) -> String {
    let mut out = String::new();
    for block in blocks {
        match block {
            Block::Paragraph(p) => {
                for inline in &p.inlines {
                    if let Inline::Text { text, .. } = inline {
                        out.push_str(text);
                    }
                }
                out.push('\n');
            }
            Block::Table(t) => {
                for cell in t.rows.iter().flat_map(|r| &r.cells) {
                    out.push_str(&all_text(&cell.blocks));
                }
            }
        }
    }
    out
}


#[test]
fn table_inside_user_block_is_kept_with_block_box() {
    let doc = compile_source("#block(fill: red, inset: 4pt)[#table(columns: 2, [a], [b])]\n#block[#grid(columns: 1, [c])]");
    let text = all_text(&doc.model.body);
    for t in ["a", "b", "c"] {
        assert!(text.contains(t), "lost {t}: {text:?}");
    }
}

#[test]
fn empty_tables_are_skipped() {
    let doc = compile_source("#table()\n#grid()\nafter");
    let bytes = typst_docx::ooxml::write_docx(&doc.model).unwrap();
    let xml = zip_part(&bytes, "word/document.xml");
    // Word rejects a table without rows.
    for table in xml.split("<w:tbl>").skip(1) {
        let table = &table[..table.find("</w:tbl>").unwrap()];
        assert!(table.contains("<w:tr>"), "table without rows: {table}");
    }
    assert!(xml.contains("after"));
}

#[test]
fn nested_lists_use_typst_markers() {
    let doc = compile_source("- a\n  - b\n    - c");
    let text = all_text(&doc.model.body);
    assert!(text.contains('•') && text.contains('‣') && text.contains('–'), "{text:?}");
}

#[test]
fn rowspans_become_vertical_merges() {
    let doc = compile_source("#table(columns: 2, table.cell(rowspan: 2)[x], [y], [z])");
    let bytes = typst_docx::ooxml::write_docx(&doc.model).unwrap();
    let xml = zip_part(&bytes, "word/document.xml");
    assert!(xml.contains(r#"<w:vMerge w:val="restart"/>"#));
    assert!(xml.contains("<w:vMerge/>"));
}

#[test]
fn roman_page_numbers_become_formatted_fields() {
    let doc = compile_source(
        "#set page(height: 200pt, footer: context counter(page).display(\"i\"))\nA\n#pagebreak()\nB",
    );
    let bytes = typst_docx::ooxml::write_docx(&doc.model).unwrap();
    let header = zip_part(&bytes, "word/header1.xml");
    assert!(header.contains(r"PAGE \* roman"), "{header}");
}

#[test]
fn context_in_nested_content_sees_its_real_page() {
    let doc = compile_source(
        "#set page(height: 200pt)\nA\n#pagebreak()\n#block[#context here().page()]\n#table([#context here().page()])",
    );
    let text = all_text(&doc.model.body);
    assert!(!text.contains('1'), "nested context should report page 2: {text:?}");
    assert_eq!(text.matches('2').count(), 2, "{text:?}");
}

#[test]
fn page_break_drops_weak_spacing() {
    let doc = compile_source("A\n#pagebreak()\nB");
    let b = doc
        .model
        .body
        .iter()
        .find_map(|b| match b {
            Block::Paragraph(p) if p.props.page_break_before => Some(p),
            _ => None,
        })
        .expect("paragraph after break");
    assert!(b.props.space_before.abs() < 1e-9, "space before {}", b.props.space_before);
}

/// Texts of page-anchored text boxes in body paragraphs, per Word page.
fn body_text_boxes_by_page(blocks: &[Block]) -> Vec<Vec<String>> {
    let mut pages = vec![Vec::new()];
    for block in blocks {
        let Block::Paragraph(p) = block else { continue };
        if p.props.page_break_before {
            pages.push(Vec::new());
        }
        let drawings: Vec<Drawing> = p
            .inlines
            .iter()
            .filter_map(|i| match i {
                Inline::Drawing(d) => Some(d.clone()),
                _ => None,
            })
            .collect();
        pages.last_mut().unwrap().extend(text_boxes(&drawings));
    }
    pages
}

#[test]
fn placed_content_becomes_anchored_text_on_its_page() {
    let doc = compile_source(
        "#set page(height: 200pt, margin: 0pt)\n\
         #let at(x, y, body) = place(top + left, dx: x, dy: y, body)\n\
         #block(width: 100%, height: 100%)[#at(72pt, 40pt)[first] #at(72pt, 60pt)[#at(0pt, 10pt)[nested]]]\n\
         #pagebreak()\n\
         Flow text\n\
         #at(100pt, 80pt)[second]",
    );
    let pages = body_text_boxes_by_page(&doc.model.body);
    assert_eq!(pages.len(), 2, "{pages:?}");
    assert_eq!(pages[0], vec!["first", "nested"]);
    assert_eq!(pages[1], vec!["second"]);
    let bytes = typst_docx::ooxml::write_docx(&doc.model).unwrap();
    let xml = zip_part(&bytes, "word/document.xml");
    assert!(xml.contains(r#"behindDoc="0""#), "body drawings should be in front");
}

fn first_paragraph(doc: &DocxDocument) -> &typst_docx::model::Paragraph {
    doc.model
        .body
        .iter()
        .find_map(|b| match b {
            Block::Paragraph(p) if !p.inlines.is_empty() => Some(p),
            _ => None,
        })
        .expect("a paragraph")
}

#[test]
fn pad_becomes_paragraph_indents() {
    let doc = compile_source("#pad(left: 18pt, right: 10pt)[#set par(hanging-indent: 9pt)\nPadded text]");
    let par = first_paragraph(&doc);
    assert!(!par.inlines.iter().any(|i| matches!(i, Inline::Picture(_))), "pad was embedded as an image");
    assert!((par.props.indent_left - 27.0).abs() < 1e-6, "left {}", par.props.indent_left);
    assert!((par.props.indent_right - 10.0).abs() < 1e-6, "right {}", par.props.indent_right);
    assert!((par.props.indent_first + 9.0).abs() < 1e-6, "first {}", par.props.indent_first);
    assert!(all_text(&doc.model.body).contains("Padded text"));
}

#[test]
fn fixed_width_boxes_keep_their_width() {
    // Tab-like boxes from imported Word documents: an empty one and one with
    // content must both take their full width before the following text.
    let doc = compile_source("#box(width: 36pt)[]#box(width: 72pt)[ab])x");
    let par = first_paragraph(&doc);
    assert!(!par.inlines.iter().any(|i| matches!(i, Inline::Picture(_))));
    let spaces: Vec<f64> = par
        .inlines
        .iter()
        .filter_map(|i| match i {
            Inline::Text { text, props } if text == " " => props.spacing,
            _ => None,
        })
        .collect();
    assert_eq!(spaces.len(), 2, "inlines: {:?}", par.inlines);
    // Each space run plus one space character fills its box: 36pt for the
    // empty box, 72pt minus the width of "ab" (about 10pt) for the other.
    let space = 36.0 - spaces[0];
    assert!(space > 1.0 && space < 6.0, "spacing {spaces:?}");
    let ab = 72.0 - (spaces[1] + space);
    assert!(ab > 6.0 && ab < 16.0, "spacing {spaces:?}");
    let text = all_text(&doc.model.body);
    assert!(text.contains("ab") && text.contains(")x"), "{text:?}");
}

/// The paragraphs (`<w:p>…</w:p>`) of a part, without nested text boxes.
fn paragraphs_of(xml: &str) -> Vec<&str> {
    xml.split("<w:p>").skip(1).map(|p| p.split("</w:p>").next().unwrap_or("")).collect()
}

const STYLED: &str = concat!(
    "#set text(font: \"Liberation Serif\", size: 12pt)\n",
    "#show heading: set text(size: 14pt)\n",
    "= Motion to Strike\n",
    "First paragraph of ordinary body text that sets the common look.\n\n",
    "Second paragraph of ordinary body text, with *bold words* inside it.\n\n",
    "#text(size: 9pt)[Small print that differs from the body.]\n",
    "== Argument\n",
    "Third paragraph of body text.\n",
);

#[test]
fn styles_part_defines_normal_from_the_body_text_and_headings() {
    let doc = compile_source(STYLED);
    let bytes = typst_docx::ooxml::write_docx(&doc.model).unwrap();
    let styles = zip_part(&bytes, "word/styles.xml");
    let normal = styles.split(r#"w:styleId="Normal""#).nth(1).unwrap().split("</w:style>").next().unwrap();
    assert!(normal.contains(r#"w:ascii="Liberation Serif""#), "{normal}");
    assert!(normal.contains(r#"<w:sz w:val="24"/>"#), "{normal}");
    for (id, name, level) in [("Heading1", "heading 1", 0), ("Heading2", "heading 2", 1)] {
        let style = styles
            .split(&format!(r#"w:styleId="{id}""#))
            .nth(1)
            .unwrap_or_else(|| panic!("no {id} in {styles}"))
            .split("</w:style>")
            .next()
            .unwrap();
        assert!(style.contains(&format!(r#"<w:name w:val="{name}"/>"#)), "{style}");
        assert!(style.contains(r#"<w:basedOn w:val="Normal"/>"#), "{style}");
        assert!(style.contains(&format!(r#"<w:outlineLvl w:val="{level}"/>"#)), "{style}");
        assert!(style.contains("<w:b/>"), "{style}");
        assert!(style.contains(r#"<w:sz w:val="28"/>"#), "{style}");
    }
}

#[test]
fn body_paragraphs_use_styles_and_keep_only_their_differences() {
    let doc = compile_source(STYLED);
    let bytes = typst_docx::ooxml::write_docx(&doc.model).unwrap();
    let document = zip_part(&bytes, "word/document.xml");
    let paragraphs = paragraphs_of(&document);
    let find = |needle: &str| *paragraphs.iter().find(|p| p.contains(needle)).unwrap_or_else(|| panic!("no {needle}"));

    let heading = find("Motion to Strike");
    assert!(heading.contains(r#"<w:pStyle w:val="Heading1"/>"#), "{heading}");
    assert!(!heading.contains("<w:outlineLvl"), "outline level comes from the style: {heading}");
    assert!(!heading.contains("<w:rFonts"), "{heading}");
    assert!(!heading.contains("<w:sz "), "{heading}");
    assert!(find("Argument").contains(r#"<w:pStyle w:val="Heading2"/>"#));

    let body = find("First paragraph");
    assert!(!body.contains("<w:pStyle"), "Normal is the default: {body}");
    assert!(!body.contains("<w:rFonts"), "font comes from Normal: {body}");
    assert!(!body.contains("<w:sz "), "size comes from Normal: {body}");

    let bold = find("bold words");
    assert!(bold.contains("<w:b/>"), "{bold}");

    let small = find("Small print");
    assert!(small.contains(r#"<w:sz w:val="18"/>"#), "differences stay direct: {small}");
}

#[test]
fn styled_export_keeps_the_same_layout() {
    let doc = compile("california-pleading.typ");
    let bytes = typst_docx::ooxml::write_docx(&doc.model).unwrap();
    let document = zip_part(&bytes, "word/document.xml");
    let styles = zip_part(&bytes, "word/styles.xml");
    // Exact line heights the layout depends on are still present, either on the
    // paragraph or in the style it uses.
    assert!(document.contains(r#"w:lineRule="exact""#) || styles.contains(r#"w:lineRule="exact""#));
    // Most body paragraphs no longer repeat the body font.
    let paragraphs = paragraphs_of(&document);
    let with_font = paragraphs.iter().filter(|p| p.contains("<w:rFonts")).count();
    assert!(with_font * 4 < paragraphs.len(), "{with_font} of {} paragraphs set a font", paragraphs.len());
}
