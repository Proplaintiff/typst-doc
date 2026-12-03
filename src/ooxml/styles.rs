//! Named paragraph styles, so the package reads like a document made in Word.
//!
//! `Normal` takes the formatting most body text uses and each outline level gets a
//! `Heading N` style from its headings. Paragraphs then name their style and write only
//! what differs from it, so changing `Normal` in Word restyles the body. The layout is
//! unchanged: every value a paragraph had is either in its style or written on it.

use std::collections::HashMap;
use std::fmt::Write;
use std::hash::Hash;

use super::xml::esc;
use crate::model::{Align, Block, Inline, ParProps, Paragraph, Rgb, RunProps};
use crate::units::{half_points, twips};

/// Run formatting of the document defaults. A run that names no font or size gets
/// these, as it did before styles existed.
pub const DEFAULT_FONT: &str = "Times New Roman";
pub const DEFAULT_SIZE: f64 = 11.0;

/// The paragraph formatting a style can hold, in twips so values compare exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ParLook {
    pub align: Align,
    pub line_exact: Option<i64>,
    pub before: i64,
    pub after: i64,
    pub left: i64,
    pub right: i64,
    /// Positive for a first-line indent, negative for a hanging indent.
    pub first: i64,
}

impl ParLook {
    pub fn of(props: &ParProps) -> Self {
        Self {
            align: props.align,
            line_exact: props.line_exact.map(|line| twips(line).max(1)),
            before: twips(props.space_before.max(0.0)),
            after: twips(props.space_after.max(0.0)),
            left: twips(props.indent_left),
            right: twips(props.indent_right),
            first: twips(props.indent_first),
        }
    }
}

/// The run formatting a style can hold, with the document defaults filled in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunLook {
    pub font: String,
    /// Half-points.
    pub size: i64,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub color: Option<Rgb>,
}

impl RunLook {
    pub fn of(props: &RunProps) -> Self {
        Self {
            font: props.font.clone().unwrap_or_else(|| DEFAULT_FONT.into()),
            size: half_points(props.size.unwrap_or(DEFAULT_SIZE)).max(1),
            bold: props.bold,
            italic: props.italic,
            underline: props.underline,
            strike: props.strike,
            color: props.color,
        }
    }
}

impl Default for RunLook {
    fn default() -> Self {
        Self::of(&RunProps::default())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParStyle {
    pub id: String,
    pub name: String,
    pub outline_level: Option<u8>,
    pub par: ParLook,
    pub run: RunLook,
}

impl ParStyle {
    fn normal(par: ParLook, run: RunLook) -> Self {
        Self { id: "Normal".into(), name: "Normal".into(), outline_level: None, par, run }
    }

    pub fn is_normal(&self) -> bool {
        self.outline_level.is_none()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct StyleSheet {
    pub normal: ParStyle,
    /// One style per outline level that occurs, in level order.
    pub headings: Vec<ParStyle>,
}

impl Default for StyleSheet {
    fn default() -> Self {
        Self { normal: ParStyle::normal(ParLook::default(), RunLook::default()), headings: Vec::new() }
    }
}

/// Counts weighted votes and returns the winner; ties go to the first value seen.
struct Votes<K> {
    order: Vec<K>,
    weights: HashMap<K, usize>,
}

impl<K: Clone + Eq + Hash> Votes<K> {
    fn new() -> Self {
        Self { order: Vec::new(), weights: HashMap::new() }
    }

    fn add(&mut self, key: K, weight: usize) {
        if !self.weights.contains_key(&key) {
            self.order.push(key.clone());
        }
        *self.weights.entry(key).or_default() += weight;
    }

    fn winner(&self) -> Option<K> {
        let mut best: Option<(&K, usize)> = None;
        for key in &self.order {
            let weight = self.weights[key];
            if best.is_none_or(|(_, top)| weight > top) {
                best = Some((key, weight));
            }
        }
        best.map(|(key, _)| key.clone())
    }
}

/// A paragraph with text, and its text runs weighted by how many characters they show.
struct Sample<'a> {
    props: &'a ParProps,
    runs: Vec<(&'a RunProps, usize)>,
}

impl Sample<'_> {
    fn weight(&self) -> usize {
        self.runs.iter().map(|(_, chars)| chars).sum()
    }
}

fn samples<'a>(blocks: &'a [Block], out: &mut Vec<Sample<'a>>) {
    for block in blocks {
        match block {
            Block::Paragraph(par) => {
                if let Some(sample) = sample_of(par) {
                    out.push(sample);
                }
            }
            Block::Table(table) => {
                for cell in table.rows.iter().flat_map(|row| &row.cells) {
                    samples(&cell.blocks, out);
                }
            }
        }
    }
}

fn sample_of(par: &Paragraph) -> Option<Sample<'_>> {
    let runs: Vec<_> = par
        .inlines
        .iter()
        .filter_map(|inline| match inline {
            Inline::Text { text, props } => {
                let chars = text.chars().filter(|c| !c.is_whitespace()).count();
                (chars > 0).then_some((props, chars))
            }
            _ => None,
        })
        .collect();
    (!runs.is_empty()).then_some(Sample { props: &par.props, runs })
}

/// The most common value of each paragraph property, weighted by text.
fn par_look(samples: &[&Sample]) -> ParLook {
    let mut align = Votes::new();
    let mut line = Votes::new();
    let mut before = Votes::new();
    let mut after = Votes::new();
    let mut left = Votes::new();
    let mut right = Votes::new();
    let mut first = Votes::new();
    for sample in samples {
        let look = ParLook::of(sample.props);
        let weight = sample.weight();
        align.add(look.align, weight);
        line.add(look.line_exact, weight);
        before.add(look.before, weight);
        after.add(look.after, weight);
        left.add(look.left, weight);
        right.add(look.right, weight);
        first.add(look.first, weight);
    }
    ParLook {
        align: align.winner().unwrap_or_default(),
        line_exact: line.winner().flatten(),
        before: before.winner().unwrap_or(0),
        after: after.winner().unwrap_or(0),
        left: left.winner().unwrap_or(0),
        right: right.winner().unwrap_or(0),
        // A style never holds a hanging indent: a paragraph's own first-line indent
        // could not then switch it off, since Word lets `hanging` win.
        first: first.winner().unwrap_or(0).max(0),
    }
}

/// The most common run look, weighted by characters. Normal is never bold, italic,
/// underlined or struck: emphasis stays on the runs that have it.
fn run_look(samples: &[&Sample], emphasis: bool) -> RunLook {
    let mut font = Votes::new();
    let mut size = Votes::new();
    let mut color = Votes::new();
    let mut flags = Votes::new();
    for (props, chars) in samples.iter().flat_map(|sample| &sample.runs) {
        let look = RunLook::of(props);
        font.add(look.font, *chars);
        size.add(look.size, *chars);
        color.add(look.color, *chars);
        flags.add((look.bold, look.italic, look.underline, look.strike), *chars);
    }
    let fallback = RunLook::default();
    let (bold, italic, underline, strike) =
        if emphasis { flags.winner().unwrap_or_default() } else { Default::default() };
    RunLook {
        font: font.winner().unwrap_or(fallback.font),
        size: size.winner().unwrap_or(fallback.size),
        bold,
        italic,
        underline,
        strike,
        color: color.winner().flatten(),
    }
}

impl StyleSheet {
    /// Styles for a document body: `Normal` from its body text and a heading style for
    /// each outline level its headings use.
    pub fn from_blocks(blocks: &[Block]) -> Self {
        let mut all = Vec::new();
        samples(blocks, &mut all);
        let body: Vec<&Sample> = all.iter().filter(|s| s.props.outline_level.is_none()).collect();
        let normal = if body.is_empty() {
            Self::default().normal
        } else {
            ParStyle::normal(par_look(&body), run_look(&body, false))
        };
        let mut levels: Vec<u8> = all.iter().filter_map(|s| s.props.outline_level).collect();
        levels.sort_unstable();
        levels.dedup();
        let headings = levels
            .into_iter()
            .map(|level| {
                let these: Vec<&Sample> =
                    all.iter().filter(|s| s.props.outline_level == Some(level)).collect();
                ParStyle {
                    id: format!("Heading{}", level + 1),
                    name: format!("heading {}", level + 1),
                    outline_level: Some(level),
                    par: par_look(&these),
                    run: run_look(&these, true),
                }
            })
            .collect();
        Self { normal, headings }
    }

    /// The style a paragraph uses: its heading level's, else `Normal`.
    pub fn style_for(&self, props: &ParProps) -> &ParStyle {
        props
            .outline_level
            .and_then(|level| self.headings.iter().find(|s| s.outline_level == Some(level)))
            .unwrap_or(&self.normal)
    }
}

fn align_value(align: Align) -> &'static str {
    match align {
        Align::Left => "left",
        Align::Center => "center",
        Align::Right => "right",
        Align::Justify => "both",
    }
}

/// `<w:spacing>`, `<w:ind>` and `<w:jc>` for what differs from `base`; everything when
/// there is no base. In the order Word's schema wants them.
pub fn write_par_look(out: &mut String, look: &ParLook, base: Option<&ParLook>) {
    let differs = |pick: fn(&ParLook) -> i64| base.is_none_or(|b| pick(b) != pick(look));
    let line_differs = base.is_none_or(|b| b.line_exact != look.line_exact);
    let mut spacing = String::new();
    if differs(|l| l.before) {
        let _ = write!(spacing, r#" w:before="{}""#, look.before);
    }
    if differs(|l| l.after) {
        let _ = write!(spacing, r#" w:after="{}""#, look.after);
    }
    if line_differs {
        match look.line_exact {
            Some(line) => {
                let _ = write!(spacing, r#" w:line="{line}" w:lineRule="exact""#);
            }
            None => spacing.push_str(r#" w:line="240" w:lineRule="auto""#),
        }
    }
    if !spacing.is_empty() {
        let _ = write!(out, "<w:spacing{spacing}/>");
    }
    if differs(|l| l.left) || differs(|l| l.right) || differs(|l| l.first) {
        let first = if look.first >= 0 {
            format!(r#"w:firstLine="{}""#, look.first)
        } else {
            format!(r#"w:hanging="{}""#, -look.first)
        };
        let _ = write!(out, r#"<w:ind w:left="{}" w:right="{}" {first}/>"#, look.left, look.right);
    }
    if base.is_none_or(|b| b.align != look.align) {
        let _ = write!(out, r#"<w:jc w:val="{}"/>"#, align_value(look.align));
    }
}

/// Run properties for what differs from `base` (everything set when there is no base),
/// in schema order, without the `<w:rPr>` wrapper. `extra` holds properties that never
/// come from a style, already in schema position after colour.
fn write_run_look(out: &mut String, look: &RunLook, base: Option<&RunLook>, extra: &str, tail: &str) {
    if base.is_none_or(|b| b.font != look.font) {
        let f = esc(&look.font);
        let _ = write!(out, r#"<w:rFonts w:ascii="{f}" w:hAnsi="{f}" w:eastAsia="{f}" w:cs="{f}"/>"#);
    }
    let toggle = |out: &mut String, on: bool, was: Option<bool>, tags: &[&str]| {
        if was == Some(on) || (was.is_none() && !on) {
            return;
        }
        for tag in tags {
            if on {
                let _ = write!(out, "<w:{tag}/>");
            } else {
                let _ = write!(out, r#"<w:{tag} w:val="0"/>"#);
            }
        }
    };
    toggle(out, look.bold, base.map(|b| b.bold), &["b", "bCs"]);
    toggle(out, look.italic, base.map(|b| b.italic), &["i", "iCs"]);
    toggle(out, look.strike, base.map(|b| b.strike), &["strike"]);
    if base.is_none_or(|b| b.color != look.color) {
        match look.color {
            Some(color) => {
                let _ = write!(out, r#"<w:color w:val="{}"/>"#, color.hex());
            }
            None if base.is_some() => out.push_str(r#"<w:color w:val="auto"/>"#),
            None => {}
        }
    }
    out.push_str(extra);
    if base.is_none_or(|b| b.size != look.size) {
        let _ = write!(out, r#"<w:sz w:val="{0}"/><w:szCs w:val="{0}"/>"#, look.size);
    }
    if base.is_none_or(|b| b.underline != look.underline) && (look.underline || base.is_some()) {
        let _ = write!(out, r#"<w:u w:val="{}"/>"#, if look.underline { "single" } else { "none" });
    }
    out.push_str(tail);
}

/// `<w:rPr>` for a run: what differs from its paragraph style, plus the properties
/// styles never hold. Nothing when the run looks exactly like its style.
pub fn write_run_diff(out: &mut String, props: &RunProps, base: &RunLook) {
    let mut extra = String::new();
    if let Some(spacing) = props.spacing {
        let _ = write!(extra, r#"<w:spacing w:val="{}"/>"#, twips(spacing));
    }
    if let Some(raise) = props.raise {
        let _ = write!(extra, r#"<w:position w:val="{}"/>"#, half_points(raise));
    }
    let tail = match props.vert_align {
        Some(crate::model::VertAlign::Superscript) => r#"<w:vertAlign w:val="superscript"/>"#,
        Some(crate::model::VertAlign::Subscript) => r#"<w:vertAlign w:val="subscript"/>"#,
        None => "",
    };
    let mut body = String::new();
    write_run_look(&mut body, &RunLook::of(props), Some(base), &extra, tail);
    if !body.is_empty() {
        let _ = write!(out, "<w:rPr>{body}</w:rPr>");
    }
}

fn write_style(out: &mut String, style: &ParStyle) {
    if style.is_normal() {
        out.push_str(r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/>"#);
    } else {
        let _ = write!(
            out,
            concat!(
                r#"<w:style w:type="paragraph" w:styleId="{}"><w:name w:val="{}"/>"#,
                r#"<w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:uiPriority w:val="9"/><w:qFormat/>"#
            ),
            style.id, style.name
        );
    }
    out.push_str("<w:pPr>");
    write_par_look(out, &style.par, None);
    if let Some(level) = style.outline_level {
        let _ = write!(out, r#"<w:outlineLvl w:val="{level}"/>"#);
    }
    out.push_str("</w:pPr><w:rPr>");
    write_run_look(out, &style.run, None, "", "");
    out.push_str("</w:rPr></w:style>");
}

/// The `word/styles.xml` part.
pub fn styles_part(sheet: &StyleSheet) -> String {
    let mut out = format!(
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
            r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
            r#"<w:docDefaults><w:rPrDefault><w:rPr>"#,
            r#"<w:rFonts w:ascii="{f}" w:hAnsi="{f}" w:eastAsia="{f}" w:cs="{f}"/>"#,
            r#"<w:sz w:val="{s}"/><w:szCs w:val="{s}"/><w:lang w:val="en-US" w:eastAsia="en-US" w:bidi="ar-SA"/>"#,
            r#"</w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:widowControl/>"#,
            r#"<w:spacing w:before="0" w:after="0" w:line="240" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>"#,
        ),
        f = DEFAULT_FONT,
        s = half_points(DEFAULT_SIZE),
    );
    write_style(&mut out, &sheet.normal);
    for heading in &sheet.headings {
        write_style(&mut out, heading);
    }
    out.push_str(concat!(
        r#"<w:style w:type="character" w:default="1" w:styleId="DefaultParagraphFont"><w:name w:val="Default Paragraph Font"/><w:uiPriority w:val="1"/><w:semiHidden/></w:style>"#,
        r#"<w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:semiHidden/>"#,
        r#"<w:tblPr><w:tblInd w:w="0" w:type="dxa"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="0" w:type="dxa"/>"#,
        r#"<w:bottom w:w="0" w:type="dxa"/><w:right w:w="0" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style>"#,
        r#"</w:styles>"#,
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn par(level: Option<u8>, align: Align, runs: &[(&str, RunProps)]) -> Block {
        Block::Paragraph(Paragraph {
            props: ParProps { outline_level: level, align, line_exact: Some(24.0), ..Default::default() },
            inlines: runs
                .iter()
                .map(|(text, props)| Inline::Text { text: (*text).into(), props: props.clone() })
                .collect(),
        })
    }

    fn run(font: &str, size: f64, bold: bool) -> RunProps {
        RunProps { font: Some(font.into()), size: Some(size), bold, ..Default::default() }
    }

    #[test]
    fn normal_takes_the_look_of_most_body_text() {
        let sheet = StyleSheet::from_blocks(&[
            par(None, Align::Left, &[("a long body paragraph", run("Arial", 12.0, false))]),
            par(None, Align::Center, &[("short", run("Georgia", 9.0, false))]),
            par(None, Align::Left, &[("bold body words here", run("Arial", 12.0, true))]),
        ]);
        let normal = &sheet.normal;
        assert_eq!(normal.run.font, "Arial");
        assert_eq!(normal.run.size, 24);
        assert!(!normal.run.bold, "emphasis stays on runs");
        assert_eq!(normal.par.align, Align::Left);
        assert_eq!(normal.par.line_exact, Some(480));
        assert!(sheet.headings.is_empty());
    }

    #[test]
    fn each_outline_level_gets_its_own_heading_style() {
        let sheet = StyleSheet::from_blocks(&[
            par(Some(1), Align::Left, &[("Sub", run("Arial", 12.0, true))]),
            par(Some(0), Align::Center, &[("Title", run("Arial", 14.0, true))]),
            par(None, Align::Left, &[("body", run("Arial", 12.0, false))]),
        ]);
        let ids: Vec<_> = sheet.headings.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["Heading1", "Heading2"]);
        assert_eq!(sheet.headings[0].par.align, Align::Center);
        assert!(sheet.headings[0].run.bold);
        assert_eq!(sheet.headings[0].run.size, 28);
    }

    #[test]
    fn a_style_never_holds_a_hanging_indent() {
        let mut block = par(None, Align::Left, &[("listed text", run("Arial", 12.0, false))]);
        if let Block::Paragraph(p) = &mut block {
            p.props.indent_first = -18.0;
        }
        assert_eq!(StyleSheet::from_blocks(&[block]).normal.par.first, 0);
    }

    #[test]
    fn run_diff_writes_only_what_differs() {
        let base = RunLook::of(&run("Arial", 12.0, true));
        let mut same = String::new();
        write_run_diff(&mut same, &run("Arial", 12.0, true), &base);
        assert_eq!(same, "");

        let mut plain = String::new();
        write_run_diff(&mut plain, &run("Arial", 10.0, false), &base);
        assert_eq!(plain, r#"<w:rPr><w:b w:val="0"/><w:bCs w:val="0"/><w:sz w:val="20"/><w:szCs w:val="20"/></w:rPr>"#);
    }

    #[test]
    fn par_diff_switches_exact_lines_back_to_single() {
        let base = ParLook { line_exact: Some(480), ..Default::default() };
        let mut out = String::new();
        write_par_look(&mut out, &ParLook::default(), Some(&base));
        assert_eq!(out, r#"<w:spacing w:line="240" w:lineRule="auto"/>"#);
    }

    #[test]
    fn styles_part_lists_normal_then_headings() {
        let sheet = StyleSheet::from_blocks(&[
            par(Some(0), Align::Center, &[("Title", run("Arial", 14.0, true))]),
            par(None, Align::Left, &[("body", run("Arial", 12.0, false))]),
        ]);
        let xml = styles_part(&sheet);
        let normal = xml.find(r#"w:styleId="Normal""#).unwrap();
        let heading = xml.find(r#"w:styleId="Heading1""#).unwrap();
        assert!(normal < heading);
        assert!(xml.contains(r#"<w:name w:val="heading 1"/><w:basedOn w:val="Normal"/>"#));
    }
}
