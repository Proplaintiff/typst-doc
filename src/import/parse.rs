//! Body content: sections, paragraphs, runs and fields.

use roxmltree::Node;

use super::context::Ctx;
use super::ir::*;
use super::shapes;
use super::styles::{parse_ppr, parse_rpr};
use super::table::parse_table;
use super::xml::*;

/// A block-level item, or the end of a section (a `w:sectPr`).
#[allow(clippy::large_enum_variant)]
pub enum Item<'a, 'i> {
    Blk(Blk),
    SectionEnd(Node<'a, 'i>),
}

/// Parses block-level children of a container (body, cell, header...).
pub fn parse_blocks(ctx: &mut Ctx, node: Node) -> Vec<Blk> {
    parse_items(ctx, node)
        .into_iter()
        .filter_map(|item| match item {
            Item::Blk(blk) => Some(blk),
            Item::SectionEnd(_) => None,
        })
        .collect()
}

/// Like [`parse_blocks`], keeping section ends.
pub fn parse_items<'a, 'i>(ctx: &mut Ctx, node: Node<'a, 'i>) -> Vec<Item<'a, 'i>> {
    let mut out = Vec::new();
    collect_items(ctx, node, &mut out);
    out
}

fn collect_items<'a, 'i>(ctx: &mut Ctx, node: Node<'a, 'i>, out: &mut Vec<Item<'a, 'i>>) {
    ctx.nested(|ctx| collect_children(ctx, node, out));
}

fn collect_children<'a, 'i>(ctx: &mut Ctx, node: Node<'a, 'i>, out: &mut Vec<Item<'a, 'i>>) {
    for child in node.elements() {
        if child.is(W, "p") {
            let (blocks, sect) = parse_par(ctx, child);
            out.extend(blocks.into_iter().map(Item::Blk));
            if let Some(sect) = sect {
                out.push(Item::SectionEnd(sect));
            }
        } else if child.is(W, "tbl") {
            out.push(Item::Blk(Blk::Table(parse_table(ctx, child))));
        } else if child.is(W, "sdt") {
            if let Some(content) = child.child(W, "sdtContent") {
                collect_items(ctx, content, out);
            }
        } else if child.is(W, "customXml") || child.is(W, "ins") || child.is(W, "moveTo") {
            collect_items(ctx, child, out);
        } else if child.is(MC, "AlternateContent") {
            if let Some(branch) = alternate(child) {
                collect_items(ctx, branch, out);
            }
        } else if child.is(W, "sectPr") {
            out.push(Item::SectionEnd(child));
        } else if child.is(W, "altChunk") {
            ctx.warn("embedded documents (altChunk) were skipped");
        }
    }
}

/// Chooses the branch of `mc:AlternateContent` to read: the DrawingML
/// choice if present, else the fallback (usually VML).
pub fn alternate<'a, 'i>(node: Node<'a, 'i>) -> Option<Node<'a, 'i>> {
    const SUPPORTED: [&str; 5] = ["wps", "wpg", "wp14", "w14", "a14"];
    node.children_named(MC, "Choice")
        .find(|c| c.attribute("Requires").unwrap_or("").split_whitespace().all(|r| SUPPORTED.contains(&r)))
        .or_else(|| node.child(MC, "Fallback"))
}

/// Parses a paragraph. Page breaks inside it split it into several blocks.
fn parse_par<'a, 'i>(ctx: &mut Ctx, node: Node<'a, 'i>) -> (Vec<Blk>, Option<Node<'a, 'i>>) {
    let ppr = node.child(W, "pPr");
    let style = ppr.and_then(|p| p.w_val("pStyle"));
    let layer = ctx.table_layers.last().cloned();
    let (mut props, base_run) = ctx.styles.par_style(style, layer.as_ref());
    let direct = ppr.map(parse_ppr).unwrap_or_default();

    let num = direct.num.clone().or_else(|| props.num.clone());
    let mut list = None;
    if let Some((id, level)) = &num {
        if let Some(def) = ctx.numbering.level(id, *level) {
            props.overlay(&def.par);
        }
        list = ctx.numbering.next(id, *level);
    }
    props.overlay(&direct);
    props.num = num;
    let heading = props.outline.or_else(|| ctx.styles.heading_level(style));

    let mut mark = base_run.clone();
    if let Some(rpr) = ppr.and_then(|p| p.child(W, "rPr")) {
        mark.overlay(&parse_rpr(rpr, &ctx.styles.theme));
    }
    if let Some(item) = &mut list {
        // The label is formatted like the paragraph mark plus the level.
        let mut props = mark.clone();
        props.overlay(&item.props);
        item.props = props;
    }
    let mut runs = Runs::new(base_run);
    runs.children(ctx, node);
    let inlines = runs.finish();

    let template = Par { props, mark, heading, list, inlines: Vec::new() };
    let blocks = split_at_breaks(template, inlines);
    let sect = ppr.and_then(|p| p.child(W, "sectPr"));
    (blocks, sect)
}

/// Splits paragraph content at page and column breaks.
fn split_at_breaks(template: Par, inlines: Vec<Inl>) -> Vec<Blk> {
    let mut out = Vec::new();
    if template.props.page_break_before == Some(true) {
        out.push(Blk::PageBreak);
    }
    let mut current = Vec::new();
    let mut first = true;
    for inline in inlines {
        let brk = match inline {
            Inl::PageBreak => Blk::PageBreak,
            Inl::ColumnBreak => Blk::ColumnBreak,
            other => {
                current.push(other);
                continue;
            }
        };
        // Text before the break stays on this page; a break at the very
        // start leaves no paragraph behind.
        if !(first && current.is_empty()) {
            out.push(Blk::Par(piece(&template, std::mem::take(&mut current), first)));
        }
        out.push(brk);
        first = false;
    }
    // The rest. An empty remainder after a break takes no line (as
    // LibreOffice renders Word documents).
    if first || !current.is_empty() {
        out.push(Blk::Par(piece(&template, current, first)));
    }
    out
}

fn piece(template: &Par, inlines: Vec<Inl>, first: bool) -> Par {
    let mut par = template.clone();
    par.inlines = inlines;
    if !first {
        // Continuations are not new list items or headings.
        par.list = None;
        par.heading = None;
        par.props.indent_first = Some(0.0);
    }
    par
}

/// Maximum nesting of fields (nested hyperlink fields become nested links).
const MAX_FIELD_DEPTH: usize = 16;

/// A field being read: its instruction, and the result shown by Word.
struct Field {
    instr: String,
    in_result: bool,
    result: Vec<Inl>,
    props: RunProps,
    /// The state of a legacy form checkbox.
    checked: Option<bool>,
}

/// Collects the inline content of a paragraph.
pub struct Runs {
    base: RunProps,
    inlines: Vec<Inl>,
    fields: Vec<Field>,
    /// Field starts beyond the nesting limit, ignored with their ends.
    ignored_fields: usize,
}

impl Runs {
    pub fn new(base: RunProps) -> Self {
        Self { base, inlines: Vec::new(), fields: Vec::new(), ignored_fields: 0 }
    }

    /// The collected inlines (closing any unterminated fields).
    pub fn finish(mut self) -> Vec<Inl> {
        while !self.fields.is_empty() {
            self.end_field();
        }
        self.inlines
    }

    fn push(&mut self, inline: Inl) {
        let target = match self.fields.last_mut() {
            Some(field) if field.in_result => &mut field.result,
            Some(_) => return, // inside a field instruction
            None => &mut self.inlines,
        };
        push_merged(target, inline);
    }

    /// Reads the inline children of a paragraph-like element.
    pub fn children(&mut self, ctx: &mut Ctx, node: Node) {
        ctx.nested(|ctx| self.children_inner(ctx, node));
    }

    fn children_inner(&mut self, ctx: &mut Ctx, node: Node) {
        for child in node.elements() {
            let ns = child.tag_name().namespace();
            let name = child.tag_name().name();
            if ns == Some(MC) && name == "AlternateContent" {
                if let Some(branch) = alternate(child) {
                    self.children(ctx, branch);
                }
                continue;
            }
            if ns == Some("http://schemas.openxmlformats.org/officeDocument/2006/math") {
                if name == "oMath" || name == "oMathPara" {
                    ctx.warn("equations were converted to plain text");
                    let text: String = child.descendants().filter(|n| n.is_text()).filter_map(|n| n.text()).collect();
                    self.push(Inl::Text { text, props: self.base.clone() });
                }
                continue;
            }
            if ns != Some(W) {
                continue;
            }
            match name {
                "r" => self.run(ctx, child),
                "hyperlink" => {
                    let url = child.attribute((R, "id")).and_then(|id| ctx.external_url(id));
                    match url {
                        Some(url) => {
                            self.begin_result(format!("HYPERLINK \"{url}\""));
                            self.children(ctx, child);
                            self.end_field();
                        }
                        None => self.children(ctx, child),
                    }
                }
                "fldSimple" => {
                    let instr = child.w_attr("instr").unwrap_or("").to_string();
                    self.begin_result(instr);
                    self.children(ctx, child);
                    self.end_field();
                }
                "ins" | "moveTo" | "smartTag" | "customXml" | "bdo" | "dir" => self.children(ctx, child),
                "sdt" => {
                    if let Some(content) = child.child(W, "sdtContent") {
                        self.children(ctx, content);
                    }
                }
                _ => {} // deletions, bookmarks, proofing marks, comments
            }
        }
    }

    fn run(&mut self, ctx: &mut Ctx, node: Node) {
        let mut props = self.base.clone();
        if let Some(rpr) = node.child(W, "rPr") {
            if let Some(style) = rpr.w_val("rStyle") {
                props.overlay(&ctx.styles.char_style(style));
            }
            props.overlay(&parse_rpr(rpr, &ctx.styles.theme));
        }
        for child in node.elements() {
            if child.is(MC, "AlternateContent") {
                if let Some(branch) = alternate(child) {
                    for inner in branch.elements() {
                        self.run_child(ctx, inner, &props);
                    }
                }
                continue;
            }
            self.run_child(ctx, child, &props);
        }
    }

    fn run_child(&mut self, ctx: &mut Ctx, child: Node, props: &RunProps) {
        if child.tag_name().namespace() != Some(W) {
            return;
        }
        let text = |s: &str| Inl::Text { text: s.to_string(), props: props.clone() };
        match child.tag_name().name() {
            "t" => {
                if props.hidden != Some(true) {
                    let t = child.text().unwrap_or("");
                    // Tabs inside text runs behave like tab characters.
                    for (i, part) in t.split('\t').enumerate() {
                        if i > 0 {
                            self.push(Inl::Tab { props: props.clone() });
                        }
                        if !part.is_empty() {
                            self.push(text(part));
                        }
                    }
                }
            }
            "tab" | "ptab" => self.push(Inl::Tab { props: props.clone() }),
            "br" => match child.w_attr("type") {
                Some("page") => self.push(Inl::PageBreak),
                Some("column") => self.push(Inl::ColumnBreak),
                _ => self.push(Inl::Break),
            },
            "cr" => self.push(Inl::Break),
            "noBreakHyphen" => self.push(text("\u{2011}")),
            "softHyphen" => self.push(text("\u{ad}")),
            "sym" => {
                if let Some(c) = child.w_attr("char").and_then(symbol_char) {
                    self.push(text(&c.to_string()));
                }
            }
            "fldChar" => match child.w_attr("fldCharType") {
                Some("begin") => {
                    self.begin_field(String::new(), props.clone());
                    let checkbox = child.child(W, "ffData").and_then(|d| d.child(W, "checkBox"));
                    if let Some(checkbox) = checkbox {
                        let state = checkbox.child(W, "checked").or_else(|| checkbox.child(W, "default"));
                        if let Some(field) = self.fields.last_mut() {
                            field.checked = Some(on_off(state).unwrap_or(false));
                        }
                    }
                }
                Some("separate") => {
                    if let Some(field) = self.fields.last_mut() {
                        field.in_result = true;
                    }
                }
                Some("end") => self.end_field(),
                _ => {}
            },
            "instrText" => {
                if let Some(field) = self.fields.last_mut().filter(|f| !f.in_result) {
                    field.instr.push_str(child.text().unwrap_or(""));
                }
            }
            "drawing" => {
                if let Some(inline) = shapes::drawing(ctx, child) {
                    self.push(inline);
                }
            }
            "pict" | "object" => {
                for inline in shapes::vml(ctx, child) {
                    self.push(inline);
                }
            }
            "footnoteReference" | "endnoteReference" => {
                let notes = if child.tag_name().name() == "footnoteReference" { &ctx.footnotes } else { &ctx.endnotes };
                if let Some(blocks) = child.w_attr("id").and_then(|id| notes.get(id)) {
                    self.push(Inl::Footnote(blocks.clone()));
                }
            }
            _ => {}
        }
    }

    /// Starts a field whose children are its result (hyperlinks, simple
    /// fields).
    fn begin_result(&mut self, instr: String) {
        let depth = self.fields.len();
        self.begin_field(instr, self.base.clone());
        if self.fields.len() > depth
            && let Some(field) = self.fields.last_mut()
        {
            field.in_result = true;
        }
    }

    fn begin_field(&mut self, instr: String, props: RunProps) {
        if self.fields.len() >= MAX_FIELD_DEPTH {
            self.ignored_fields += 1;
            return;
        }
        self.fields.push(Field { instr, in_result: false, result: Vec::new(), props, checked: None });
    }

    fn end_field(&mut self) {
        if self.ignored_fields > 0 {
            self.ignored_fields -= 1;
            return;
        }
        let Some(field) = self.fields.pop() else { return };
        let instr = field.instr.trim();
        let keyword = instr.split_whitespace().next().unwrap_or("").to_ascii_uppercase();
        match keyword.as_str() {
            "PAGE" => self.push(Inl::Field { kind: FieldKind::Page, props: field.props }),
            "FORMCHECKBOX" => {
                let glyph = if field.checked == Some(true) { "☒" } else { "☐" };
                self.push(Inl::Text { text: glyph.into(), props: field.props });
            }
            "NUMPAGES" | "SECTIONPAGES" => self.push(Inl::Field { kind: FieldKind::NumPages, props: field.props }),
            "HYPERLINK" => match hyperlink_target(instr) {
                Some(url) => self.push(Inl::Link { url, inlines: field.result }),
                None => field.result.into_iter().for_each(|i| self.push(i)),
            },
            _ => field.result.into_iter().for_each(|i| self.push(i)),
        }
    }
}

/// Appends an inline, merging text with the same formatting.
fn push_merged(target: &mut Vec<Inl>, inline: Inl) {
    if let Inl::Text { text, props } = &inline
        && let Some(Inl::Text { text: prev, props: prev_props }) = target.last_mut()
        && prev_props == props
    {
        prev.push_str(text);
        return;
    }
    target.push(inline);
}

/// The URL of a `HYPERLINK "url"` field (not `\l` bookmarks).
fn hyperlink_target(instr: &str) -> Option<String> {
    let rest = instr.split_once(char::is_whitespace)?.1.trim();
    if rest.starts_with("\\l") {
        return None;
    }
    let url = rest.trim_start_matches('"');
    let url = url.split('"').next()?.trim();
    (!url.is_empty()).then(|| url.to_string())
}

/// Maps `w:sym` characters (often in the Symbol or Wingdings private-use
/// range) to Unicode.
fn symbol_char(code: &str) -> Option<char> {
    let n = u32::from_str_radix(code, 16).ok()?;
    let low = if (0xF000..=0xF0FF).contains(&n) { n - 0xF000 } else { n };
    Some(match low {
        0xB7 => '•',
        0xA7 => '▪',
        0xD8 => '➢',
        0xFC => '✓',
        0xA8 => '☐',
        0x6F => '☐',
        0xFE => '☒',
        _ => char::from_u32(low)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hyperlink_targets() {
        assert_eq!(hyperlink_target(r#"HYPERLINK "https://x.org" \o "tip""#).as_deref(), Some("https://x.org"));
        assert_eq!(hyperlink_target(r#"HYPERLINK \l "_Toc1""#), None);
    }

    #[test]
    fn breaks_split_paragraphs() {
        let par = Par { props: ParProps::default(), mark: RunProps::default(), heading: None, list: None, inlines: vec![] };
        let text = |t: &str| Inl::Text { text: t.into(), props: RunProps::default() };
        let blocks = split_at_breaks(par.clone(), vec![text("a"), Inl::PageBreak, text("b")]);
        assert!(matches!(blocks.as_slice(), [Blk::Par(_), Blk::PageBreak, Blk::Par(_)]));
        let blocks = split_at_breaks(par, vec![Inl::PageBreak]);
        assert!(matches!(blocks.as_slice(), [Blk::PageBreak]));
    }
}
