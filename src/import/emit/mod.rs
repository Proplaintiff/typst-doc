//! Writes the import model as Typst source.
//!
//! The output keeps Word's look: page setup, fonts, exact line pitch and
//! paragraph spacing are reproduced with set rules, and paragraphs that
//! differ from the document defaults get scoped set rules. Headings become
//! Typst headings styled after Word's heading styles.

mod blocks;
mod inline;
pub mod metrics;
mod page;
mod syntax;

use std::collections::BTreeMap;
use std::fmt::Write;

use super::ir::*;
use metrics::{Edges, FALLBACK, FontMetrics, LineMetrics, edges};
use syntax::{pt, string};

/// What the writer needs besides the sections.
pub struct DocInfo {
    pub sections: Vec<Section>,
    /// Paragraph and run properties of the default paragraph style.
    pub base_par: ParProps,
    pub base_run: RunProps,
    pub default_tab: f64,
    pub hyphenate: bool,
    pub even_odd_headers: bool,
}

/// Resolved paragraph look, compared against a base to find differences.
#[derive(Debug, Clone)]
pub struct Look {
    pub align: Align,
    pub left: f64,
    pub right: f64,
    /// First-line indent; negative for hanging.
    pub first: f64,
    pub edges: Edges,
    pub border_top: Option<Stroke>,
    pub border_bottom: Option<Stroke>,
}

/// The formatting paragraphs of one kind are written relative to.
#[derive(Debug, Clone)]
pub struct Base {
    pub run: RunProps,
    pub look: Look,
}

pub struct Writer<'a> {
    metrics: &'a dyn FontMetrics,
    base: Base,
    headings: BTreeMap<u8, Base>,
    /// Typst paragraph and block spacing (the most common Word gap).
    spacing: f64,
    default_tab: f64,
    page: PageSetup,
}

/// Writes a whole document.
pub fn write(doc: &DocInfo, metrics: &dyn FontMetrics, source_name: &str) -> String {
    let mut w = Writer::new(doc, metrics);
    let mut out = String::new();
    let name: String = source_name.chars().map(|c| if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') { ' ' } else { c }).collect();
    let _ = writeln!(out, "// Converted from {name} by typst-docx.\n");
    let Some(first) = doc.sections.first() else { return out };
    w.page = first.page.clone();
    // Text and paragraph rules come first so that headers, footers and the
    // background (laid out with the page's styles) see them too.
    out.push_str(&w.preamble(doc.hyphenate));
    out.push_str(&w.page_rule(first, doc.even_odd_headers));
    out.push('\n');
    let mut prev: Option<&Section> = None;
    // Sections with a different first page are found through markers.
    let section_marks = doc
        .sections
        .iter()
        .any(|s| s.title_page && (s.header.first.is_some() || s.footer.first.is_some()));
    // The page geometry in effect (continuous sections keep the page).
    let mut page = first.page.clone();
    for section in &doc.sections {
        if let Some(prev) = prev {
            out.push_str(&w.section_start(prev, section, doc.even_odd_headers));
            if section.start != SectionStart::Continuous {
                page = section.page.clone();
            }
        }
        w.page = page.clone();
        if section_marks {
            out.push_str("#metadata(none) <docx-section>\n\n");
        }
        out.push_str(&w.section_body(section, &page));
        prev = Some(section);
    }
    out
}

impl<'a> Writer<'a> {
    fn new(doc: &DocInfo, metrics: &'a dyn FontMetrics) -> Self {
        let mut w = Writer {
            metrics,
            base: Base { run: doc.base_run.clone(), look: blank_look() },
            headings: BTreeMap::new(),
            spacing: 0.0,
            default_tab: doc.default_tab,
            page: PageSetup::default(),
        };
        // The defaults are the formatting most body text actually uses, so
        // that as few paragraphs and runs as possible need their own rules.
        if let Some((font, size)) = dominant_text(doc) {
            w.base.run.font = font;
            w.base.run.size = Some(size);
        }
        w.base.look = w.look(&doc.base_par, &w.base.run);
        if let Some(look) = dominant_look(&w, doc) {
            w.base.look = look;
        }
        // Side indents have no document-wide setting: paragraphs are padded
        // relative to the text area.
        w.base.look.left = 0.0;
        w.base.look.right = 0.0;
        w.base.look.first = w.base.look.first.max(0.0);
        let mut headings = BTreeMap::new();
        for section in &doc.sections {
            collect_headings(&w, &section.body, &mut headings);
        }
        w.headings = headings;
        w.spacing = common_gap(doc);
        w
    }

    /// A section's body: padded to its own margins when it continues on a
    /// page with other margins, and laid out in its columns.
    fn section_body(&mut self, section: &Section, page: &PageSetup) -> String {
        let p = &section.page;
        let (dl, dr) = (p.left - page.left, p.right - page.right);
        let width = page.width - page.left - page.right - dl - dr;
        let body = if p.columns > 1 { self.columns(section, width) } else { self.blocks(&section.body, width, true) };
        if dl.abs() > 0.01 || dr.abs() > 0.01 {
            format!("#pad(left: {}, right: {})[\n{body}]\n\n", pt(dl), pt(dr))
        } else {
            body
        }
    }

    /// Multi-column content. Unequal columns split at column breaks become
    /// a grid; otherwise Typst's `columns`.
    fn columns(&mut self, section: &Section, width: f64) -> String {
        let p = &section.page;
        let chunks: Vec<&[Blk]> = section.body.split(|b| matches!(b, Blk::ColumnBreak)).collect();
        if !p.column_widths.is_empty() && chunks.len() > 1 && chunks.len() <= p.column_widths.len() {
            let widths: Vec<String> = p.column_widths.iter().map(|(w, _)| pt(*w)).collect();
            let gutters: Vec<String> =
                p.column_widths.iter().take(p.column_widths.len() - 1).map(|(_, s)| pt(*s)).collect();
            let mut out = format!("#grid(\n  columns: ({},),\n  column-gutter: ({},),\n", widths.join(", "), gutters.join(", "));
            for (chunk, (w, _)) in chunks.iter().zip(&p.column_widths) {
                let body = self.blocks(chunk, *w, true);
                let _ = writeln!(out, "  [\n{}  ],", body);
            }
            out.push_str(")\n\n");
            return out;
        }
        let gutter = p.column_gap;
        let column = (width - gutter * f64::from(p.columns - 1)) / f64::from(p.columns);
        let body = self.blocks(&section.body, column, true);
        format!("#columns({}, gutter: {})[\n{body}]\n\n", p.columns, pt(gutter))
    }

    fn metrics_of(&self, font: Option<&str>) -> LineMetrics {
        font.and_then(|f| self.metrics.line(f)).unwrap_or(FALLBACK)
    }

    /// The look of a paragraph with these properties.
    pub fn look(&self, props: &ParProps, run: &RunProps) -> Look {
        let line = props.line.unwrap_or(LineSpacing::Auto(1.0));
        let m = self.metrics_of(run.font.as_deref());
        Look {
            align: props.align.unwrap_or_default(),
            left: props.indent_left.unwrap_or(0.0),
            right: props.indent_right.unwrap_or(0.0),
            first: props.indent_first.unwrap_or(0.0),
            edges: edges(line, m, run.size_pt()),
            border_top: props.border_top.clone().flatten(),
            border_bottom: props.border_bottom.clone().flatten(),
        }
    }

    /// Document-wide set rules.
    fn preamble(&self, hyphenate: bool) -> String {
        let b = &self.base;
        let mut out = String::new();
        let mut text = vec![];
        if let Some(font) = &b.run.font {
            text.push(format!("font: {}", string(font)));
        }
        text.push(format!("size: {}", pt(b.run.size_pt())));
        text.push(format!("top-edge: {}, bottom-edge: {}", b.look.edges.top, b.look.edges.bottom));
        if !hyphenate {
            text.push("hyphenate: false".into());
        }
        // Word neither kerns nor uses ligatures unless asked to.
        text.push("kerning: false, ligatures: false".into());
        if let Some(color) = b.run.color.as_deref().filter(|c| *c != "000000") {
            text.push(format!("fill: {}", syntax::color(color)));
        }
        let _ = writeln!(out, "#set text({})", text.join(", "));
        // Word fills lines greedily and never shrinks spaces when justifying.
        let mut par = vec![
            "leading: 0pt".to_string(),
            format!("spacing: {}", pt(self.spacing)),
            "linebreaks: \"simple\"".into(),
            "justification-limits: (spacing: (min: 100%, max: 1000%))".into(),
        ];
        if b.look.align == Align::Justify {
            par.push("justify: true".into());
        }
        par.extend(indent_args(&b.look));
        let _ = writeln!(out, "#set par({})", par.join(", "));
        let _ = writeln!(out, "#set block(spacing: {})", pt(self.spacing));
        match b.look.align {
            Align::Center => out.push_str("#set align(center)\n"),
            Align::Right => out.push_str("#set align(right)\n"),
            _ => {}
        }
        if !self.headings.is_empty() {
            let _ = writeln!(out, "#show heading: set block(above: {0}, below: {0})", pt(self.spacing));
            let _ = writeln!(out, "#show heading: set text(size: {}, weight: \"regular\")", pt(b.run.size_pt()));
            for (level, heading) in &self.headings {
                let rules = self.heading_rules(heading);
                for rule in rules {
                    let _ = writeln!(out, "#show heading.where(level: {}): {rule}", level + 1);
                }
            }
        }
        out.push('\n');
        out
    }

    /// Set rules that turn a default heading into one with `heading`'s look.
    fn heading_rules(&self, heading: &Base) -> Vec<String> {
        let mut rules = Vec::new();
        let mut text = inline::text_args(&heading.run, &RunProps { bold: Some(false), ..self.base.run.clone() });
        if heading.look.edges.top != self.base.look.edges.top || heading.look.edges.bottom != self.base.look.edges.bottom {
            text.push(format!("top-edge: {}, bottom-edge: {}", heading.look.edges.top, heading.look.edges.bottom));
        }
        if heading.run.is_bold() {
            text.push("weight: \"bold\"".into());
        }
        if heading.run.is_italic() {
            text.push("style: \"italic\"".into());
        }
        if !text.is_empty() {
            rules.push(format!("set text({})", text.join(", ")));
        }
        match heading.look.align {
            Align::Center => rules.push("set align(center)".into()),
            Align::Right => rules.push("set align(right)".into()),
            _ => {}
        }
        if heading.run.caps == Some(true) {
            rules.push("upper".into());
        }
        if heading.run.underline == Some(true) {
            rules.push("underline".into());
        }
        rules
    }
}

fn blank_look() -> Look {
    Look {
        align: Align::Left,
        left: 0.0,
        right: 0.0,
        first: 0.0,
        edges: Edges { top: String::new(), bottom: String::new(), height: 0.0 },
        border_top: None,
        border_bottom: None,
    }
}

/// `first-line-indent` / `hanging-indent` arguments for a look.
pub fn indent_args(look: &Look) -> Vec<String> {
    if look.first > 0.0 {
        vec![format!("first-line-indent: (amount: {}, all: true)", pt(look.first)), "hanging-indent: 0pt".into()]
    } else if look.first < 0.0 {
        vec!["first-line-indent: 0pt".into(), format!("hanging-indent: {}", pt(-look.first))]
    } else {
        vec!["first-line-indent: 0pt".into(), "hanging-indent: 0pt".into()]
    }
}

/// The font and size of most body text, by character count.
fn dominant_text(doc: &DocInfo) -> Option<(Option<String>, f64)> {
    let mut counts: BTreeMap<(Option<String>, i64), usize> = BTreeMap::new();
    for section in &doc.sections {
        for block in &section.body {
            if let Blk::Par(par) = block {
                for inline in &par.inlines {
                    if let Inl::Text { text, props } = inline {
                        let key = (props.font.clone(), (props.size_pt() * 100.0).round() as i64);
                        *counts.entry(key).or_default() += text.chars().count();
                    }
                }
            }
        }
    }
    let ((font, size), _) = counts.into_iter().max_by_key(|(_, n)| *n)?;
    Some((font, size as f64 / 100.0))
}

/// The most common look of non-empty body paragraphs.
fn dominant_look(w: &Writer, doc: &DocInfo) -> Option<Look> {
    let mut counts: Vec<(Look, usize)> = Vec::new();
    for section in &doc.sections {
        for block in &section.body {
            let Blk::Par(par) = block else { continue };
            if par.is_empty() || par.heading.is_some() || par.list.is_some() {
                continue;
            }
            let look = w.look(&par.props, &par.mark);
            match counts.iter_mut().find(|(l, _)| same_look(l, &look)) {
                Some((_, n)) => *n += 1,
                None => counts.push((look, 1)),
            }
        }
    }
    counts.into_iter().max_by_key(|(_, n)| *n).map(|(look, _)| look)
}

fn same_look(a: &Look, b: &Look) -> bool {
    a.align == b.align
        && (a.left - b.left).abs() < 0.01
        && (a.right - b.right).abs() < 0.01
        && (a.first - b.first).abs() < 0.01
        && a.edges.top == b.edges.top
        && a.edges.bottom == b.edges.bottom
}

/// The first paragraph of each heading level defines that level's look.
fn collect_headings(w: &Writer, blocks: &[Blk], out: &mut BTreeMap<u8, Base>) {
    for block in blocks {
        if let Blk::Par(par) = block
            && let Some(level) = par.heading
        {
            out.entry(level).or_insert_with(|| Base { run: par.mark.clone(), look: w.look(&par.props, &par.mark) });
        }
    }
}

/// The most common gap (the larger of space after and space before) between consecutive
/// non-empty body paragraphs.
fn common_gap(doc: &DocInfo) -> f64 {
    let mut counts: BTreeMap<i64, usize> = BTreeMap::new();
    for section in &doc.sections {
        let mut prev_after: Option<f64> = None;
        for block in &section.body {
            match block {
                Blk::Par(par) if !par.is_empty() => {
                    if let Some(after) = prev_after {
                        let gap = after.max(par.props.before.unwrap_or(0.0));
                        *counts.entry((gap * 100.0).round() as i64).or_default() += 1;
                    }
                    prev_after = Some(par.props.after.unwrap_or(0.0));
                }
                Blk::Par(_) => {}
                _ => prev_after = None,
            }
        }
    }
    counts.into_iter().max_by_key(|&(_, n)| n).map_or_else(
        || doc.base_par.after.unwrap_or(0.0) + doc.base_par.before.unwrap_or(0.0),
        |(gap, _)| gap as f64 / 100.0,
    )
}
