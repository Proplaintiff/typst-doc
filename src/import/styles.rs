//! Styles (`styles.xml`) and theme fonts, and resolution of style chains.

use std::collections::HashMap;

use roxmltree::Node;

use super::ir::*;
use super::xml::*;

/// Theme fonts referenced by `w:rFonts w:asciiTheme`.
#[derive(Debug, Clone, Default)]
pub struct Theme {
    pub major: Option<String>,
    pub minor: Option<String>,
}

/// One style definition.
#[derive(Debug, Clone, Default)]
pub struct Style {
    pub kind: String,
    pub name: String,
    pub based_on: Option<String>,
    pub par: ParProps,
    pub run: RunProps,
    pub table: TableProps,
}

/// Table-level properties that styles can carry.
#[derive(Debug, Clone, Default)]
pub struct TableProps {
    /// Top, left, bottom, right, insideH, insideV.
    pub borders: [Option<Option<Stroke>>; 6],
    /// Default cell margins: top, right, bottom, left.
    pub margins: [Option<f64>; 4],
}

impl TableProps {
    pub fn overlay(&mut self, other: &TableProps) {
        for (a, b) in self.borders.iter_mut().zip(&other.borders) {
            if b.is_some() {
                *a = b.clone();
            }
        }
        for (a, b) in self.margins.iter_mut().zip(&other.margins) {
            if b.is_some() {
                *a = *b;
            }
        }
    }
}

/// All styles of a document.
#[derive(Debug, Clone, Default)]
pub struct Styles {
    pub run_defaults: RunProps,
    pub par_defaults: ParProps,
    pub styles: HashMap<String, Style>,
    pub default_par: Option<String>,
    pub default_table: Option<String>,
    pub theme: Theme,
}

impl Styles {
    /// Parses `styles.xml` (and the theme for font names).
    pub fn parse(styles_xml: Option<&str>, theme_xml: Option<&str>) -> Self {
        let mut out = Styles { theme: theme_xml.map(parse_theme).unwrap_or_default(), ..Default::default() };
        // Word's defaults when styles.xml says nothing.
        out.run_defaults.size = Some(10.0);
        out.run_defaults.font = Some("Times New Roman".into());
        let Some(xml) = styles_xml else { return out };
        let Ok(doc) = super::xml::parse(xml) else { return out };
        let root = doc.root_element();
        if let Some(defaults) = root.child(W, "docDefaults") {
            if let Some(rpr) = defaults.child(W, "rPrDefault").and_then(|n| n.child(W, "rPr")) {
                let run = parse_rpr(rpr, &out.theme);
                out.run_defaults.overlay(&run);
            }
            if let Some(ppr) = defaults.child(W, "pPrDefault").and_then(|n| n.child(W, "pPr")) {
                out.par_defaults = parse_ppr(ppr);
            }
        }
        for node in root.children_named(W, "style") {
            let Some(id) = node.w_attr("styleId") else { continue };
            let kind = node.w_attr("type").unwrap_or("paragraph").to_string();
            let is_default = on_off_attr(node.w_attr("default"));
            if is_default && kind == "paragraph" {
                out.default_par = Some(id.to_string());
            }
            if is_default && kind == "table" {
                out.default_table = Some(id.to_string());
            }
            let style = Style {
                name: node.w_val("name").unwrap_or(id).to_string(),
                based_on: node.w_val("basedOn").map(str::to_string),
                par: node.child(W, "pPr").map(parse_ppr).unwrap_or_default(),
                run: node.child(W, "rPr").map(|n| parse_rpr(n, &out.theme)).unwrap_or_default(),
                table: node.child(W, "tblPr").map(parse_tblpr).unwrap_or_default(),
                kind,
            };
            out.styles.insert(id.to_string(), style);
        }
        out
    }

    /// The chain of styles from the root ancestor down to `id`.
    fn chain(&self, id: &str) -> Vec<&Style> {
        let mut chain = Vec::new();
        let mut next = Some(id);
        while let Some(id) = next {
            let Some(style) = self.styles.get(id) else { break };
            if chain.len() > 32 {
                break; // cyclic basedOn
            }
            chain.push(style);
            next = style.based_on.as_deref();
        }
        chain.reverse();
        chain
    }

    /// Resolved paragraph and run properties of a paragraph style. A table
    /// style's properties (`table`) sit between the document defaults and
    /// the paragraph style.
    pub fn par_style(&self, id: Option<&str>, table: Option<&(ParProps, RunProps)>) -> (ParProps, RunProps) {
        let mut par = self.par_defaults.clone();
        let mut run = self.run_defaults.clone();
        if let Some((tpar, trun)) = table {
            par.overlay(tpar);
            run.overlay(trun);
        }
        let id = id.or(self.default_par.as_deref());
        if let Some(id) = id {
            for style in self.chain(id) {
                par.overlay(&style.par);
                run.overlay(&style.run);
            }
        }
        (par, run)
    }

    /// Run properties added by a character style.
    pub fn char_style(&self, id: &str) -> RunProps {
        let mut run = RunProps::default();
        for style in self.chain(id) {
            run.overlay(&style.run);
        }
        run
    }

    /// Resolved table properties of a table style.
    pub fn table_style(&self, id: Option<&str>) -> (TableProps, ParProps, RunProps) {
        let mut table = TableProps::default();
        let mut par = ParProps::default();
        let mut run = RunProps::default();
        if let Some(id) = id.or(self.default_table.as_deref()) {
            for style in self.chain(id) {
                table.overlay(&style.table);
                par.overlay(&style.par);
                run.overlay(&style.run);
            }
        }
        (table, par, run)
    }

    /// The heading level a paragraph style implies (`heading 1` → 0).
    pub fn heading_level(&self, id: Option<&str>) -> Option<u8> {
        let id = id?;
        for style in self.chain(id).into_iter().rev() {
            let name = style.name.to_ascii_lowercase();
            if let Some(n) = name.strip_prefix("heading ").and_then(|n| n.trim().parse::<u8>().ok()) {
                return (1..=9).contains(&n).then(|| n - 1);
            }
            if name == "title" {
                return Some(0);
            }
        }
        None
    }
}

fn on_off_attr(value: Option<&str>) -> bool {
    matches!(value, Some("1" | "true" | "on"))
}

fn parse_theme(xml: &str) -> Theme {
    let Ok(doc) = super::xml::parse(xml) else { return Theme::default() };
    let latin = |name: &str| {
        doc.descendants()
            .find(|n| n.is(A, name))
            .and_then(|n| n.child(A, "latin"))
            .and_then(|n| n.attribute("typeface"))
            .filter(|f| !f.is_empty())
            .map(str::to_string)
    };
    Theme { major: latin("majorFont"), minor: latin("minorFont") }
}

/// Parses `w:rPr`.
pub fn parse_rpr(node: Node, theme: &Theme) -> RunProps {
    let mut run = RunProps::default();
    for child in node.elements() {
        if child.tag_name().namespace() != Some(W) {
            continue;
        }
        let val = child.w_attr("val");
        match child.tag_name().name() {
            "rFonts" => run.font = font_name(child, theme),
            // Half-points, or a length with a unit in strict documents;
            // Word's own limit is 1638pt.
            "sz" => {
                run.size = val
                    .and_then(|v| unit_points(v).or_else(|| number(v).map(|n| n / 2.0)))
                    .map(|v| v.clamp(1.0, 1638.0))
            }
            "b" => run.bold = on_off(Some(child)),
            "i" => run.italic = on_off(Some(child)),
            "u" => run.underline = Some(!matches!(val, Some("none"))),
            "strike" | "dstrike" => run.strike = on_off(Some(child)),
            "color" => run.color = Some(val.and_then(hex_color).unwrap_or_else(|| "000000".into())),
            "highlight" => run.highlight = val.and_then(highlight_color).map(str::to_string),
            "shd" => {
                if let Some(fill) = child.w_attr("fill").and_then(hex_color) {
                    run.highlight = Some(fill);
                }
            }
            "caps" => run.caps = on_off(Some(child)),
            "smallCaps" => run.small_caps = on_off(Some(child)),
            "vanish" => run.hidden = on_off(Some(child)),
            "spacing" => run.spacing = val.and_then(twips),
            "vertAlign" => {
                run.vert = match val {
                    Some("superscript") => Some(Vert::Super),
                    Some("subscript") => Some(Vert::Sub),
                    _ => Some(Vert::Baseline),
                }
            }
            _ => {}
        }
    }
    run
}

fn font_name(node: Node, theme: &Theme) -> Option<String> {
    if let Some(font) = node.w_attr("ascii").or_else(|| node.w_attr("hAnsi")) {
        return Some(font.to_string());
    }
    let themed = node.w_attr("asciiTheme").or_else(|| node.w_attr("hAnsiTheme"))?;
    if themed.starts_with("major") { theme.major.clone() } else { theme.minor.clone() }
}

/// Parses `w:pPr`.
pub fn parse_ppr(node: Node) -> ParProps {
    let mut par = ParProps::default();
    for child in node.elements() {
        if child.tag_name().namespace() != Some(W) {
            continue;
        }
        match child.tag_name().name() {
            "jc" => {
                par.align = Some(match child.w_attr("val") {
                    Some("center") => Align::Center,
                    Some("right" | "end") => Align::Right,
                    Some("both" | "distribute" | "lowKashida" | "mediumKashida" | "highKashida" | "thaiDistribute") => {
                        Align::Justify
                    }
                    _ => Align::Left,
                })
            }
            "ind" => parse_ind(child, &mut par),
            "spacing" => parse_spacing(child, &mut par),
            "contextualSpacing" => par.contextual = on_off(Some(child)),
            "keepNext" => par.keep_next = on_off(Some(child)),
            "pageBreakBefore" => par.page_break_before = on_off(Some(child)),
            "outlineLvl" => {
                par.outline = child.w_attr("val").and_then(|v| v.parse::<u8>().ok()).filter(|&l| l < 9)
            }
            "numPr" => {
                let id = child.w_val("numId").unwrap_or("0").to_string();
                let level = child.w_val("ilvl").and_then(|v| v.parse().ok()).unwrap_or(0);
                par.num = Some((id, level));
            }
            "tabs" => {
                for tab in child.children_named(W, "tab") {
                    let Some(pos) = tab.w_attr("pos").and_then(twips) else { continue };
                    let kind = match tab.w_attr("val") {
                        Some("center") => TabKind::Center,
                        Some("right" | "end") => TabKind::Right,
                        Some("decimal") => TabKind::Decimal,
                        Some("clear") => TabKind::Clear,
                        _ => TabKind::Left,
                    };
                    par.tabs.push(TabStop { pos, kind });
                }
            }
            "pBdr" => {
                if let Some(top) = child.child(W, "top") {
                    par.border_top = Some(parse_border(top));
                }
                if let Some(bottom) = child.child(W, "bottom") {
                    par.border_bottom = Some(parse_border(bottom));
                }
            }
            _ => {}
        }
    }
    par
}

fn parse_ind(node: Node, par: &mut ParProps) {
    let get = |names: &[&str]| names.iter().find_map(|n| twips_attr(node, n));
    if let Some(left) = get(&["left", "start"]) {
        par.indent_left = Some(left);
    }
    if let Some(right) = get(&["right", "end"]) {
        par.indent_right = Some(right);
    }
    if let Some(hanging) = get(&["hanging"]) {
        par.indent_first = Some(-hanging);
    } else if let Some(first) = get(&["firstLine"]) {
        par.indent_first = Some(first);
    }
}

fn parse_spacing(node: Node, par: &mut ParProps) {
    if node.w_attr("beforeAutospacing").is_some_and(|v| on_off_attr(Some(v))) {
        par.before = Some(14.0);
    } else if let Some(before) = twips_attr(node, "before") {
        par.before = Some(before);
    } else if let Some(lines) = node.w_attr("beforeLines").and_then(number) {
        par.before = Some(lines / 100.0 * 12.0);
    }
    if node.w_attr("afterAutospacing").is_some_and(|v| on_off_attr(Some(v))) {
        par.after = Some(14.0);
    } else if let Some(after) = twips_attr(node, "after") {
        par.after = Some(after);
    } else if let Some(lines) = node.w_attr("afterLines").and_then(number) {
        par.after = Some(lines / 100.0 * 12.0);
    }
    if let Some(line) = node.w_attr("line").and_then(number) {
        par.line = Some(match node.w_attr("lineRule") {
            Some("exact") => LineSpacing::Exact(line / 20.0),
            Some("atLeast") => LineSpacing::AtLeast(line / 20.0),
            _ => LineSpacing::Auto(line / 240.0),
        });
    }
}

/// Parses a border element (`w:top`, `w:bottom`, ...). `None` means no line.
pub fn parse_border(node: Node) -> Option<Stroke> {
    let val = node.w_attr("val").unwrap_or("single");
    if matches!(val, "none" | "nil") {
        return None;
    }
    let width = node.w_attr("sz").and_then(number).map(|v| v / 8.0).unwrap_or(0.5);
    let color = node.w_attr("color").and_then(hex_color);
    Some(Stroke { width: width.max(0.25), color, double: val.starts_with("double") })
}

/// Parses `w:tblPr` (borders and default cell margins).
pub fn parse_tblpr(node: Node) -> TableProps {
    let mut table = TableProps::default();
    if let Some(borders) = node.child(W, "tblBorders") {
        let names = [["top", "top"], ["left", "start"], ["bottom", "bottom"], ["right", "end"], ["insideH", "insideH"], ["insideV", "insideV"]];
        for (slot, pair) in table.borders.iter_mut().zip(names) {
            if let Some(b) = pair.iter().find_map(|n| borders.child(W, n)) {
                *slot = Some(parse_border(b));
            }
        }
    }
    if let Some(mar) = node.child(W, "tblCellMar") {
        let names = [["top", "top"], ["right", "end"], ["bottom", "bottom"], ["left", "start"]];
        for (slot, pair) in table.margins.iter_mut().zip(names) {
            if let Some(m) = pair.iter().find_map(|n| mar.child(W, n)) {
                *slot = twips_attr(m, "w");
            }
        }
    }
    table
}
