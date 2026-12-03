//! Writes the intermediate [`Document`] model as a `.docx` package.

mod body;
mod drawing;
mod parts;
pub mod styles;
mod xml;

use std::fmt::Write as _;
use std::io::{Cursor, Write};

use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::model::{Document, Drawing, Section};
use styles::{RunLook, StyleSheet};
use crate::units::twips;

/// Per-package serialization state.
#[derive(Debug, Default)]
pub struct Ctx {
    next_id: u32,
    styles: StyleSheet,
    /// The run look of the paragraph being written; runs write only what differs.
    run_base: RunLook,
}

impl Ctx {
    fn new(styles: StyleSheet) -> Self {
        let run_base = styles.normal.run.clone();
        Self { next_id: 0, styles, run_base }
    }

    /// Runs `write` with runs measured against `base`, then restores the previous base.
    fn with_run_base(&mut self, base: RunLook, write: impl FnOnce(&mut Self)) {
        let previous = std::mem::replace(&mut self.run_base, base);
        write(self);
        self.run_base = previous;
    }

    /// Returns a fresh drawing id, unique within the package.
    fn next_id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id
    }
}

/// The relationship id used for media `index` in every part.
fn media_rel_id(index: usize) -> String {
    format!("rIdMedia{}", index + 1)
}

/// Serializes the document into the bytes of a `.docx` file.
pub fn write_docx(doc: &Document) -> Result<Vec<u8>, String> {
    let mut ctx = Ctx::new(StyleSheet::from_blocks(&doc.body));
    let document_xml = document_part(&mut ctx, doc);
    let header_xml = furniture_part(&mut ctx, "hdr", &doc.section.furniture);
    let first_header_xml = doc
        .section
        .first_page_furniture
        .as_ref()
        .map(|furniture| furniture_part(&mut ctx, "hdr", furniture));

    let mut files: Vec<(String, Vec<u8>)> = vec![
        ("[Content_Types].xml".into(), parts::content_types(&doc.media, first_header_xml.is_some()).into_bytes()),
        ("_rels/.rels".into(), parts::ROOT_RELS.as_bytes().to_vec()),
        ("docProps/app.xml".into(), parts::APP.as_bytes().to_vec()),
        ("docProps/core.xml".into(), parts::CORE.as_bytes().to_vec()),
        ("word/document.xml".into(), document_xml.into_bytes()),
        (
            "word/_rels/document.xml.rels".into(),
            parts::document_rels(&doc.media, first_header_xml.is_some()).into_bytes(),
        ),
        ("word/styles.xml".into(), styles::styles_part(&ctx.styles).into_bytes()),
        ("word/settings.xml".into(), parts::SETTINGS.as_bytes().to_vec()),
        ("word/fontTable.xml".into(), parts::FONT_TABLE.as_bytes().to_vec()),
        ("word/header1.xml".into(), header_xml.into_bytes()),
        ("word/_rels/header1.xml.rels".into(), parts::media_rels(&doc.media).into_bytes()),
    ];
    if let Some(first) = first_header_xml {
        files.push(("word/header2.xml".into(), first.into_bytes()));
        files.push(("word/_rels/header2.xml.rels".into(), parts::media_rels(&doc.media).into_bytes()));
    }
    for (i, media) in doc.media.iter().enumerate() {
        files.push((format!("word/media/image{}.{}", i + 1, media.ext), media.data.clone()));
    }
    zip_files(files)
}

fn zip_files(files: Vec<(String, Vec<u8>)>) -> Result<Vec<u8>, String> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in files {
        zip.start_file(name.as_str(), options).map_err(|err| format!("zip: {err}"))?;
        zip.write_all(&data).map_err(|err| format!("zip: {err}"))?;
    }
    let cursor = zip.finish().map_err(|err| format!("zip: {err}"))?;
    Ok(cursor.into_inner())
}

fn document_part(ctx: &mut Ctx, doc: &Document) -> String {
    let mut out = String::new();
    let _ = write!(
        out,
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document {}><w:body>"#,
        xml::NAMESPACES
    );
    body::write_blocks(ctx, &mut out, &doc.body);
    // The section properties must follow a paragraph; add a minimal one.
    out.push_str(concat!(
        r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="20" w:lineRule="exact"/>"#,
        r#"<w:rPr><w:sz w:val="2"/></w:rPr></w:pPr></w:p>"#
    ));
    write_section_props(&mut out, &doc.section);
    out.push_str("</w:body></w:document>");
    out
}

fn write_section_props(out: &mut String, s: &Section) {
    out.push_str(r#"<w:sectPr><w:headerReference w:type="default" r:id="rIdHeader1"/>"#);
    if s.first_page_furniture.is_some() {
        out.push_str(r#"<w:headerReference w:type="first" r:id="rIdHeader2"/>"#);
    }
    let _ = write!(
        out,
        concat!(
            r#"<w:pgSz w:w="{}" w:h="{}"/>"#,
            r#"<w:pgMar w:top="{}" w:right="{}" w:bottom="{}" w:left="{}" w:header="{}" w:footer="{}" w:gutter="0"/>"#,
            r#"<w:cols w:space="720"/>"#,
        ),
        twips(s.page_width),
        twips(s.page_height),
        twips(s.margin.top),
        twips(s.margin.right),
        twips(s.margin.bottom),
        twips(s.margin.left),
        twips(s.header_distance),
        twips(s.footer_distance),
    );
    if s.first_page_furniture.is_some() {
        out.push_str("<w:titlePg/>");
    }
    out.push_str("</w:sectPr>");
}

/// A header part holding page-anchored furniture. Its one paragraph is kept
/// tiny so it never pushes the body text down.
fn furniture_part(ctx: &mut Ctx, root: &str, furniture: &[Drawing]) -> String {
    let mut out = String::new();
    let _ = write!(
        out,
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:{root} {ns}>"#,
            r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="20" w:lineRule="exact"/>"#,
            r#"<w:rPr><w:sz w:val="2"/></w:rPr></w:pPr>"#,
        ),
        root = root,
        ns = xml::NAMESPACES
    );
    for drawing in furniture {
        out.push_str("<w:r>");
        drawing::write_anchor(ctx, &mut out, drawing, true);
        out.push_str("</w:r>");
    }
    let _ = write!(out, "</w:p></w:{root}>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Block, Inline, Paragraph};

    #[test]
    fn package_contains_required_parts() {
        let doc = Document {
            section: Section { page_width: 612.0, page_height: 792.0, ..Default::default() },
            body: vec![Block::Paragraph(Paragraph {
                inlines: vec![Inline::Text { text: "Hello".into(), props: Default::default() }],
                ..Default::default()
            })],
            media: vec![],
        };
        let bytes = write_docx(&doc).unwrap();
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        for name in [
            "[Content_Types].xml",
            "_rels/.rels",
            "word/document.xml",
            "word/_rels/document.xml.rels",
            "word/styles.xml",
            "word/header1.xml",
        ] {
            assert!(zip.by_name(name).is_ok(), "missing {name}");
        }
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut zip.by_name("word/document.xml").unwrap(), &mut xml)
            .unwrap();
        assert!(xml.contains("Hello"));
        assert!(xml.contains(r#"<w:pgSz w:w="12240" w:h="15840"/>"#));
    }
}
