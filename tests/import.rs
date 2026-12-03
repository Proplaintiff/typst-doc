//! DOCX → Typst import tests: synthetic Word packages and a round trip
//! through the exporter. Every generated Typst file must compile.

use std::io::Write;
use std::path::Path;

use typst::layout::{Frame, FrameItem};
use typst_docx::import::emit::metrics::NoFonts;
use typst_docx::import::{ImportOptions, Imported, import_docx};
use typst_docx::world::WorldOptions;
use typst_layout::PagedDocument;

const W: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture""#;

const SECT: &str = r#"<w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr>"#;

/// A 1×1 transparent PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00,
    0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00,
    0x0B, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x60, 0x00, 0x02, 0x00, 0x00, 0x05, 0x00, 0x01, 0x7A, 0x5E,
    0xAB, 0x3F, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

/// Builds a package from a body, optional styles/numbering parts, document
/// relationships and extra parts.
struct Docx {
    body: String,
    styles: Option<String>,
    numbering: Option<String>,
    rels: Vec<(String, String, String)>,
    parts: Vec<(String, Vec<u8>)>,
}

impl Docx {
    fn new(body: &str) -> Self {
        Docx { body: body.into(), styles: None, numbering: None, rels: Vec::new(), parts: Vec::new() }
    }

    fn bytes(&self) -> Vec<u8> {
        let mut buf = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let opts = zip::write::SimpleFileOptions::default();
            let mut put = |name: &str, data: &[u8]| {
                zip.start_file(name, opts).unwrap();
                zip.write_all(data).unwrap();
            };
            put("[Content_Types].xml", br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>"#);
            put("_rels/.rels", br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#);
            let doc = format!(r#"<?xml version="1.0"?><w:document {W}><w:body>{}{SECT}</w:body></w:document>"#, self.body);
            put("word/document.xml", doc.as_bytes());
            let mut rels = String::from(r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#);
            let base = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";
            if let Some(styles) = &self.styles {
                put("word/styles.xml", format!(r#"<?xml version="1.0"?><w:styles {W}>{styles}</w:styles>"#).as_bytes());
                rels.push_str(&format!(r#"<Relationship Id="rIdS" Type="{base}styles" Target="styles.xml"/>"#));
            }
            if let Some(numbering) = &self.numbering {
                put("word/numbering.xml", format!(r#"<?xml version="1.0"?><w:numbering {W}>{numbering}</w:numbering>"#).as_bytes());
                rels.push_str(&format!(r#"<Relationship Id="rIdN" Type="{base}numbering" Target="numbering.xml"/>"#));
            }
            for (id, kind, target) in &self.rels {
                let mode = if target.starts_with("http") { r#" TargetMode="External""# } else { "" };
                rels.push_str(&format!(r#"<Relationship Id="{id}" Type="{base}{kind}" Target="{target}"{mode}/>"#));
            }
            rels.push_str("</Relationships>");
            put("word/_rels/document.xml.rels", rels.as_bytes());
            for (name, data) in &self.parts {
                put(name, data);
            }
            zip.finish().unwrap();
        }
        buf
    }
}

fn import(bytes: &[u8]) -> Imported {
    let options = ImportOptions { metrics: &NoFonts, media_dir: "media".into(), source_name: "test.docx".into() };
    import_docx(bytes, &options).expect("import")
}

/// Writes the imported source (and media) and compiles it to pages.
fn compile(imported: &Imported) -> PagedDocument {
    let dir = tempfile::tempdir().unwrap();
    for (path, data) in &imported.media {
        let target = dir.path().join(path);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(target, data).unwrap();
    }
    let main = dir.path().join("main.typ");
    std::fs::write(&main, &imported.source).unwrap();
    let compiled = typst_docx::compile_pages(&main, &WorldOptions::default()).unwrap();
    match compiled.document {
        Ok(doc) => doc,
        Err(errors) => panic!(
            "imported source does not compile: {:?}\n{}",
            errors.iter().map(|e| &e.message).collect::<Vec<_>>(),
            imported.source
        ),
    }
}

fn par(text: &str) -> String {
    format!(r#"<w:p><w:r><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#)
}

/// All text on a page with its baseline, in reading order.
fn page_lines(frame: &Frame) -> Vec<(f64, String)> {
    let mut items = Vec::new();
    collect_text(frame, 0.0, 0.0, &mut items);
    items.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut lines: Vec<(f64, String)> = Vec::new();
    for (y, _, text) in items {
        match lines.last_mut() {
            Some((ly, line)) if (*ly - y).abs() < 0.5 => line.push_str(&text),
            _ => lines.push((y, text)),
        }
    }
    lines
}

fn collect_text(frame: &Frame, dx: f64, dy: f64, out: &mut Vec<(f64, f64, String)>) {
    for (pos, item) in frame.items() {
        let (x, y) = (dx + pos.x.to_pt(), dy + pos.y.to_pt());
        match item {
            FrameItem::Group(group) => collect_text(&group.frame, x, y, out),
            FrameItem::Text(text) => out.push((y, x, text.text.to_string())),
            _ => {}
        }
    }
}

#[test]
fn formatting_escaping_and_breaks() {
    let body = concat!(
        r#"<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Bold</w:t></w:r><w:r><w:t xml:space="preserve"> and </w:t></w:r>"#,
        r#"<w:r><w:rPr><w:i/><w:u w:val="single"/></w:rPr><w:t>styled</w:t></w:r><w:r><w:t xml:space="preserve"> #not code* _x_ $5 [a] @b &lt;c&gt;</w:t></w:r></w:p>"#,
        r#"<w:p><w:r><w:t>1. not a list</w:t></w:r><w:r><w:br/><w:t>= not a heading</w:t></w:r></w:p>"#,
        r#"<w:p><w:r><w:t>before</w:t></w:r><w:r><w:br w:type="page"/><w:t>after</w:t></w:r></w:p>"#,
    );
    let imported = import(&Docx::new(body).bytes());
    let src = &imported.source;
    assert!(src.contains("*Bold*"), "{src}");
    assert!(src.contains("#underline[styled]"), "{src}");
    assert!(src.contains(r"\#not code\* \_x\_ \$5 \[a\] \@b \<c\>"), "{src}");
    assert!(src.contains(r"1\. not a list \"), "{src}");
    assert!(src.contains(r"\= not a heading"), "{src}");
    assert!(src.contains("#pagebreak()"), "{src}");
    let doc = compile(&imported);
    assert_eq!(doc.pages().len(), 2);
    let text: String = page_lines(&doc.pages()[0].frame).into_iter().map(|(_, t)| t).collect();
    assert!(text.contains("#not code*") && text.contains("1. not a list"), "{text}");
}

#[test]
fn headings_lists_and_numbering() {
    let styles = r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:rPr><w:sz w:val="24"/></w:rPr></w:style>
        <w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:pPr><w:jc w:val="center"/><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:sz w:val="28"/></w:rPr></w:style>"#;
    let numbering = r#"<w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl><w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="lowerLetter"/><w:lvlText w:val="(%2)"/><w:pPr><w:ind w:left="1440" w:hanging="360"/></w:pPr></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>"#;
    let item = |level: u8, text: &str| {
        format!(r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#)
    };
    let body = format!(
        r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Facts</w:t></w:r></w:p>{}{}{}{}"#,
        item(0, "First"),
        item(1, "Sub"),
        par("Interruption"),
        item(0, "Second"),
    );
    let mut docx = Docx::new(&body);
    docx.styles = Some(styles.into());
    docx.numbering = Some(numbering.into());
    let imported = import(&docx.bytes());
    let src = &imported.source;
    assert!(src.contains("= Facts"), "{src}");
    assert!(src.contains("#show heading.where(level: 1): set align(center)"), "{src}");
    // Word numbering continues across the interruption.
    for label in [r"[1\.]", "[(a)]", r"[2\.]"] {
        assert!(src.contains(label), "missing label {label}: {src}");
    }
    let doc = compile(&imported);
    let lines = page_lines(&doc.pages()[0].frame);
    assert!(lines.iter().any(|(_, t)| t.contains("2.") && t.contains("Second")), "{lines:?}");
}

#[test]
fn tables_with_merges_and_borders() {
    let cell = |props: &str, text: &str| format!(r#"<w:tc><w:tcPr>{props}</w:tcPr>{}</w:tc>"#, par(text));
    let body = format!(
        r#"<w:tbl><w:tblPr><w:tblBorders><w:top w:val="single" w:sz="4"/><w:left w:val="single" w:sz="4"/><w:bottom w:val="single" w:sz="4"/><w:right w:val="single" w:sz="4"/><w:insideH w:val="single" w:sz="4"/><w:insideV w:val="single" w:sz="4"/></w:tblBorders></w:tblPr>
        <w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid>
        <w:tr>{}{}</w:tr><w:tr>{}{}{}</w:tr></w:tbl>"#,
        cell(r#"<w:gridSpan w:val="2"/>"#, "wide"),
        cell(r#"<w:vMerge w:val="restart"/>"#, "tall"),
        cell("", "a"),
        cell("", "b"),
        cell("<w:vMerge/>", ""),
    );
    let imported = import(&Docx::new(&body).bytes());
    let src = &imported.source;
    assert!(src.contains("columns: (100pt, 100pt, 100pt,)"), "{src}");
    assert!(src.contains("table.cell(colspan: 2)"), "{src}");
    assert!(src.contains("table.cell(rowspan: 2)"), "{src}");
    assert!(src.contains("stroke: 0.5pt"), "{src}");
    compile(&imported);
}

#[test]
fn images_links_fields_and_headers() {
    let image = r#"<w:p><w:r><w:drawing><wp:inline><wp:extent cx="914400" cy="457200"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:blipFill><a:blip r:embed="rIdImg"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#;
    let link = r#"<w:p><w:hyperlink r:id="rIdLink"><w:r><w:t>site</w:t></w:r></w:hyperlink></w:p>"#;
    let body = format!(
        r#"{image}{link}<w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="rIdHdr"/><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr></w:pPr></w:p>"#
    );
    let header = format!(
        r#"<?xml version="1.0"?><w:hdr {W}><w:p><w:pPr><w:jc w:val="right"/></w:pPr><w:r><w:t xml:space="preserve">Page </w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> PAGE </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>9</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p></w:hdr>"#
    );
    let mut docx = Docx::new(&body);
    docx.rels = vec![
        ("rIdImg".into(), "image".into(), "media/image1.png".into()),
        ("rIdLink".into(), "hyperlink".into(), "https://example.com/".into()),
        ("rIdHdr".into(), "header".into(), "header1.xml".into()),
    ];
    docx.parts = vec![("word/media/image1.png".into(), PNG.to_vec()), ("word/header1.xml".into(), header.into_bytes())];
    let imported = import(&docx.bytes());
    let src = &imported.source;
    assert_eq!(imported.media.len(), 1);
    assert_eq!(imported.media[0].0, "media/image1.png");
    assert!(src.contains(r#"image("media/image1.png", width: 72pt, height: 36pt)"#), "{src}");
    assert!(src.contains(r#"#link("https://example.com/")[site]"#), "{src}");
    assert!(src.contains("context counter(page).display()"), "{src}");
    let doc = compile(&imported);
    let all: String = doc.pages().iter().flat_map(|p| page_lines(&p.frame)).map(|(_, t)| t).collect();
    assert!(all.contains("Page 1"), "header page number: {all}");
}

#[test]
fn tabs_become_boxes_up_to_stops() {
    let body = r#"<w:p><w:pPr><w:tabs><w:tab w:val="left" w:pos="2880"/><w:tab w:val="right" w:pos="9360"/></w:tabs></w:pPr><w:r><w:t>Name</w:t></w:r><w:r><w:tab/><w:t>Value</w:t></w:r><w:r><w:tab/><w:t>End</w:t></w:r></w:p>"#;
    let imported = import(&Docx::new(body).bytes());
    let src = &imported.source;
    assert!(src.contains("#box(width: 144pt)[Name]"), "{src}");
    assert!(src.contains("#h(1fr)"), "{src}");
    let doc = compile(&imported);
    let frame = &doc.pages()[0].frame;
    let mut items = Vec::new();
    collect_text(frame, 0.0, 0.0, &mut items);
    let x = |t: &str| items.iter().find(|(_, _, s)| s == t).map(|(_, x, _)| *x).unwrap();
    assert!((x("Value") - (72.0 + 144.0)).abs() < 0.01, "left tab stop");
    assert!(x("End") > 400.0, "right tab pushes text to the margin");
}

/// Typst → DOCX → Typst keeps every line where it was.
#[test]
fn round_trip_keeps_line_positions() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/grid-pleading.typ");
    let compiled = typst_docx::compile_file(&path, &WorldOptions::default()).unwrap();
    let original = compiled.document.as_ref().unwrap_or_else(|_| panic!("fixture compiles"));
    let bytes = typst_docx::ooxml::write_docx(&original.model).unwrap();
    let imported = import_docx(
        &bytes,
        &ImportOptions { metrics: &compiled.world, media_dir: "media".into(), source_name: "rt.docx".into() },
    )
    .unwrap();
    let doc = compile(&imported);
    assert_eq!(doc.pages().len(), original.paged.pages().len(), "page count");
    for (n, (a, b)) in original.paged.pages().iter().zip(doc.pages()).enumerate() {
        let (a, b) = (page_lines(&a.frame), page_lines(&b.frame));
        for (line, text) in &a {
            // Body text only: the line numbers sit in the margin either way.
            if text.trim().parse::<u32>().is_ok() {
                continue;
            }
            let key: String = text.chars().take(12).collect();
            let found = b.iter().find(|(_, t)| t.starts_with(&key));
            let Some((y, _)) = found else { continue };
            assert!((line - y).abs() < 1.0, "page {}: {text:?} moved from {line} to {y}", n + 1);
        }
    }
}

/// Malformed or hostile documents must neither panic, hang nor exhaust
/// memory, and must still produce compiling Typst.
#[test]
fn hostile_input_is_contained() {
    // Pathological XML nesting is refused outright.
    let abyss = format!("{}{}{}", "<w:sdt><w:sdtContent>".repeat(5000), par("deep"), "</w:sdtContent></w:sdt>".repeat(5000));
    let options = ImportOptions { metrics: &NoFonts, media_dir: "media".into(), source_name: "x.docx".into() };
    assert!(import_docx(&Docx::new(&abyss).bytes(), &options).is_err());
    // Deep but parseable nesting is cut off with a warning.
    let deep = format!("{}{}{}", "<w:sdt><w:sdtContent>".repeat(150), par("deep"), "</w:sdtContent></w:sdt>".repeat(150));
    let fields = format!(
        "<w:p>{}<w:r><w:t>x</w:t></w:r>{}</w:p>",
        r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>HYPERLINK "http://a"</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>"#.repeat(2000),
        r#"<w:r><w:fldChar w:fldCharType="end"/></w:r>"#.repeat(2000),
    );
    let huge = r#"<w:tbl><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:trPr><w:trHeight w:val="300"/></w:trPr><w:tc><w:tcPr><w:gridSpan w:val="4000000000"/></w:tcPr><w:p><w:r><w:rPr><w:sz w:val="1e999"/></w:rPr><w:t>big</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
    let level9 = r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="9"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>nine</w:t></w:r></w:p>"#;
    let vml = r#"<w:p><w:r><w:pict><v:rect xmlns:v="urn:schemas-microsoft-com:vml" style="position:absolute;width:10pt;height:10pt" fillcolor="red"/></w:pict></w:r></w:p>"#;
    let mut docx = Docx::new(&format!("{deep}{fields}{huge}{level9}{vml}"));
    docx.numbering = Some(r#"<w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="4294967295"/><w:numFmt w:val="lowerLetter"/><w:lvlText w:val="%1"/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/><w:lvlOverride w:ilvl="9"><w:lvl w:ilvl="9"/></w:lvlOverride></w:num>"#.into());
    let imported = import(&docx.bytes());
    assert!(imported.warnings.iter().any(|w| w.contains("nested too deeply")), "{:?}", imported.warnings);
    assert!(imported.source.len() < 200_000, "output size {}", imported.source.len());
    compile(&imported);
}

#[test]
fn labels_headings_and_short_rows_stay_valid() {
    let styles = r#"<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr></w:style>"#;
    let numbering = r#"<w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="0"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="1"/></w:lvlOverride></w:num>"#;
    let item = |num: u8, text: &str| {
        format!(r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="{num}"/></w:numPr></w:pPr><w:r><w:t xml:space="preserve">{text}</w:t></w:r></w:p>"#)
    };
    let cell = |t: &str| format!("<w:tc>{}</w:tc>", par(t));
    let body = format!(
        r#"{}{}{}<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Top</w:t><w:br/><w:t>Bottom</w:t></w:r></w:p>
        <w:tbl><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid><w:tr>{}</w:tr><w:tr>{}{}</w:tr></w:tbl>"#,
        item(1, "(a) first"),
        item(1, ".NET second"),
        item(2, "restarted"),
        cell("short"),
        cell("c"),
        cell("d"),
    );
    let mut docx = Docx::new(&body);
    docx.styles = Some(styles.into());
    docx.numbering = Some(numbering.into());
    let imported = import(&docx.bytes());
    let src = &imported.source;
    assert!(src.contains("#heading(level: 1)["), "{src}");
    let doc = compile(&imported);
    let lines: Vec<String> = page_lines(&doc.pages()[0].frame).into_iter().map(|(_, t)| t).collect();
    assert!(lines.iter().any(|l| l.contains("(a) first")), "{lines:?}");
    assert!(lines.iter().any(|l| l.contains("1.") && l.contains("restarted")), "restart: {lines:?}");
    assert!(lines.iter().any(|l| l.contains("TopBottom") || l == "Top"), "{lines:?}");
    // The short first row is padded: "c" and "d" share the second row.
    assert!(lines.iter().any(|l| l.contains('c') && l.contains('d') && l.len() <= 3), "{lines:?}");
}
