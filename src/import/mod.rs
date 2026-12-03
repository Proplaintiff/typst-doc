//! Word (`.docx`) to Typst.
//!
//! The package is read into a resolved model (styles, numbering and
//! sections applied, see [`ir`]) and written as Typst source that keeps the
//! document's page setup, fonts and line positions. Images are extracted
//! next to the Typst file.

mod context;
pub mod emit;
pub mod ir;
mod numbering;
mod package;
mod parse;
mod shapes;
mod styles;
mod table;
mod xml;

use std::collections::HashMap;

use context::Ctx;
use emit::DocInfo;
use emit::metrics::FontMetrics;
use ir::*;
use numbering::Numbering;
use package::Package;
use parse::{Item, parse_blocks, parse_items};
use roxmltree::Node;
use styles::Styles;
use xml::*;

/// The result of an import.
pub struct Imported {
    /// The Typst source.
    pub source: String,
    /// Extracted media: path relative to the Typst file, and bytes.
    pub media: Vec<(String, Vec<u8>)>,
    /// Things that could not be converted exactly.
    pub warnings: Vec<String>,
}

/// Options for an import.
pub struct ImportOptions<'a> {
    /// Font metrics, for reproducing Word's line heights.
    pub metrics: &'a dyn FontMetrics,
    /// Folder for extracted images, relative to the Typst file.
    pub media_dir: String,
    /// Name of the source document, for the header comment.
    pub source_name: String,
}

/// Converts a `.docx` file to Typst.
pub fn import_docx(bytes: &[u8], options: &ImportOptions) -> Result<Imported, String> {
    let pkg = Package::open(bytes)?;
    let main = pkg.main_document()?;
    let text_of = |kind: &str| pkg.related(&main, kind).and_then(|p| pkg.text(&p));
    let styles = Styles::parse(text_of("styles").as_deref(), text_of("theme").as_deref());
    let num_styles = numbering_styles(&styles);
    let numbering = Numbering::parse(text_of("numbering").as_deref(), &styles.theme, num_styles);
    let settings = Settings::parse(text_of("settings").as_deref());

    let mut ctx = Ctx::new(&pkg, styles, numbering, options.media_dir.clone());
    ctx.footnotes = notes(&mut ctx, &main, "footnotes", "footnote");
    ctx.endnotes = notes(&mut ctx, &main, "endnotes", "endnote");
    if !ctx.endnotes.is_empty() {
        ctx.warn("endnotes were converted to footnotes");
    }

    let xml = pkg.text(&main).ok_or("the main document part is missing")?;
    let doc = xml::parse(&xml).map_err(|err| format!("invalid document XML: {err}"))?;
    let body = doc.root_element().child(W, "body").ok_or("the document has no body")?;
    ctx.rels = pkg.rels(&main);
    let items = parse_items(&mut ctx, body);
    let sections = sections(&mut ctx, items, &settings);

    let (base_par, base_run) = ctx.styles.par_style(None, None);
    let info = DocInfo {
        sections,
        base_par,
        base_run,
        default_tab: settings.default_tab,
        hyphenate: settings.hyphenate,
        even_odd_headers: settings.even_odd,
    };
    let source = emit::write(&info, options.metrics, &options.source_name);
    Ok(Imported { source, media: std::mem::take(&mut ctx.media), warnings: ctx.take_warnings() })
}

/// Numbering styles map style ids to numbering instances.
fn numbering_styles(styles: &Styles) -> HashMap<String, String> {
    styles
        .styles
        .iter()
        .filter(|(_, s)| s.kind == "numbering")
        .filter_map(|(id, s)| Some((id.clone(), s.par.num.as_ref()?.0.clone())))
        .collect()
}

/// Document settings that affect layout.
struct Settings {
    default_tab: f64,
    hyphenate: bool,
    even_odd: bool,
}

impl Settings {
    fn parse(xml: Option<&str>) -> Self {
        let mut out = Settings { default_tab: 36.0, hyphenate: false, even_odd: false };
        let Some(doc) = xml.and_then(|x| xml::parse(x).ok()) else { return out };
        let root = doc.root_element();
        if let Some(tab) = root.child(W, "defaultTabStop").and_then(|n| twips_attr(n, "val")) {
            out.default_tab = tab;
        }
        out.hyphenate = on_off(root.child(W, "autoHyphenation")).unwrap_or(false);
        out.even_odd = on_off(root.child(W, "evenAndOddHeaders")).unwrap_or(false);
        out
    }
}

/// Footnotes or endnotes by id (separators excluded).
fn notes(ctx: &mut Ctx, main: &str, kind: &str, element: &str) -> HashMap<String, Vec<Blk>> {
    let mut out = HashMap::new();
    let Some(part) = ctx.pkg.related(main, kind) else { return out };
    let Some(xml) = ctx.pkg.text(&part) else { return out };
    let Ok(doc) = xml::parse(&xml) else { return out };
    ctx.with_part(&part, |ctx| {
        for note in doc.root_element().elements().filter(|n| n.tag_name().name() == element) {
            if matches!(note.w_attr("type"), Some("separator" | "continuationSeparator" | "continuationNotice")) {
                continue;
            }
            let Some(id) = note.w_attr("id") else { continue };
            let mut blocks = parse_blocks(ctx, note);
            trim_note_start(&mut blocks);
            out.insert(id.to_string(), blocks);
        }
    });
    out
}

/// Removes the space Word puts after the note number.
fn trim_note_start(blocks: &mut [Blk]) {
    if let Some(Blk::Par(par)) = blocks.first_mut()
        && let Some(Inl::Text { text, .. }) = par.inlines.first_mut()
    {
        *text = text.trim_start().to_string();
    }
}

/// Groups body items into sections.
fn sections(ctx: &mut Ctx, items: Vec<Item>, settings: &Settings) -> Vec<Section> {
    let mut out: Vec<Section> = Vec::new();
    let mut body = Vec::new();
    for item in items {
        match item {
            Item::Blk(blk) => body.push(blk),
            Item::SectionEnd(node) => {
                let mut section = section_props(ctx, node, out.last(), settings);
                section.body = std::mem::take(&mut body);
                out.push(section);
            }
        }
    }
    if !body.is_empty() || out.is_empty() {
        let mut section = out.last().cloned().unwrap_or_default();
        section.body = body;
        out.push(section);
    }
    out
}

/// Page setup and headers/footers of a `w:sectPr`. Sections without their
/// own headers inherit the previous section's.
fn section_props(ctx: &mut Ctx, node: Node, prev: Option<&Section>, settings: &Settings) -> Section {
    let mut page = PageSetup::default();
    if let Some(size) = node.child(W, "pgSz") {
        page.width = twips_attr(size, "w").unwrap_or(page.width);
        page.height = twips_attr(size, "h").unwrap_or(page.height);
    }
    if let Some(mar) = node.child(W, "pgMar") {
        let get = |name: &str, default: f64| twips_attr(mar, name).unwrap_or(default);
        page.top = get("top", 72.0).abs();
        page.bottom = get("bottom", 72.0).abs();
        page.left = get("left", 72.0) + get("gutter", 0.0);
        page.right = get("right", 72.0);
        page.header = get("header", 36.0);
        page.footer = get("footer", 36.0);
    }
    if let Some(cols) = node.child(W, "cols") {
        page.columns = cols.w_attr("num").and_then(|n| n.parse().ok()).unwrap_or(1).max(1);
        page.column_gap = twips_attr(cols, "space").unwrap_or(36.0);
        if cols.w_attr("equalWidth").is_some_and(|v| matches!(v, "0" | "false")) {
            page.column_widths = cols
                .children()
                .filter(|c| c.is(W, "col"))
                .filter_map(|c| Some((twips_attr(c, "w")?, twips_attr(c, "space").unwrap_or(0.0))))
                .collect();
        }
    }
    let start = match node.w_val("type") {
        Some("continuous") => SectionStart::Continuous,
        Some("oddPage") => SectionStart::OddPage,
        Some("evenPage") => SectionStart::EvenPage,
        _ => SectionStart::NextPage,
    };
    let title_page = on_off(node.child(W, "titlePg")).unwrap_or(false);
    let mut header = prev.map(|p| p.header.clone()).unwrap_or_default();
    let mut footer = prev.map(|p| p.footer.clone()).unwrap_or_default();
    for (element, furniture) in [("headerReference", &mut header), ("footerReference", &mut footer)] {
        for reference in node.elements().filter(|n| n.is(W, element)) {
            let Some(id) = reference.attribute((R, "id")) else { continue };
            let blocks = marginal_part(ctx, id);
            match reference.w_attr("type") {
                Some("first") => furniture.first = Some(blocks),
                Some("even") => furniture.even = Some(blocks),
                _ => furniture.default = Some(blocks),
            }
        }
        if !settings.even_odd {
            furniture.even = None;
        }
    }
    Section { page, header, footer, body: Vec::new(), start, title_page }
}

/// Parses a header or footer part.
fn marginal_part(ctx: &mut Ctx, id: &str) -> Vec<Blk> {
    let Some(part) = ctx.rels.get(id).map(|r| r.target.clone()) else { return Vec::new() };
    let Some(xml) = ctx.pkg.text(&part) else { return Vec::new() };
    let Ok(doc) = xml::parse(&xml) else { return Vec::new() };
    ctx.with_part(&part, |ctx| parse_blocks(ctx, doc.root_element()))
}
