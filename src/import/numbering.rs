//! List numbering (`numbering.xml`): definitions and running counters.

use std::collections::HashMap;

use roxmltree::Node;

use super::ir::{ListItem, ParProps, RunProps};
use super::styles::{Theme, parse_ppr, parse_rpr};
use super::xml::*;

/// One level of a numbering definition.
#[derive(Debug, Clone, Default)]
pub struct Level {
    pub format: String,
    pub text: String,
    pub start: u32,
    pub par: ParProps,
    pub run: RunProps,
}

#[derive(Debug, Clone, Default)]
struct Num {
    abstract_id: String,
    overrides: HashMap<u8, Level>,
    start_overrides: HashMap<u8, u32>,
}

/// Numbering definitions plus the counters of the paragraphs seen so far.
#[derive(Debug, Default)]
pub struct Numbering {
    abstracts: HashMap<String, Vec<Level>>,
    /// Abstract definitions that link to a numbering style.
    style_links: HashMap<String, String>,
    nums: HashMap<String, Num>,
    /// Counters by abstract definition, so instances sharing one continue.
    counters: HashMap<String, Vec<Option<u32>>>,
    /// Numbering styles: style id → numId.
    num_styles: HashMap<String, String>,
}

impl Numbering {
    pub fn parse(xml: Option<&str>, theme: &Theme, num_styles: HashMap<String, String>) -> Self {
        let mut out = Numbering { num_styles, ..Default::default() };
        let Some(xml) = xml else { return out };
        let Ok(doc) = super::xml::parse(xml) else { return out };
        let root = doc.root_element();
        for node in root.children_named(W, "abstractNum") {
            let Some(id) = node.w_attr("abstractNumId") else { continue };
            if let Some(link) = node.w_val("numStyleLink") {
                out.style_links.insert(id.to_string(), link.to_string());
            }
            let mut levels = vec![Level::default(); 9];
            for lvl in node.children_named(W, "lvl") {
                let Some(i) = lvl.w_attr("ilvl").and_then(|v| v.parse::<usize>().ok()).filter(|&i| i < 9) else {
                    continue;
                };
                levels[i] = parse_level(lvl, theme);
            }
            out.abstracts.insert(id.to_string(), levels);
        }
        for node in root.children_named(W, "num") {
            let Some(id) = node.w_attr("numId") else { continue };
            let mut num = Num { abstract_id: node.w_val("abstractNumId").unwrap_or("").to_string(), ..Default::default() };
            for o in node.children_named(W, "lvlOverride") {
                let Some(level) = o.w_attr("ilvl").and_then(|v| v.parse::<u8>().ok()) else { continue };
                if let Some(start) = o.w_val("startOverride").and_then(|v| v.parse().ok()) {
                    num.start_overrides.insert(level, start);
                }
                if let Some(lvl) = o.child(W, "lvl") {
                    num.overrides.insert(level, parse_level(lvl, theme));
                }
            }
            out.nums.insert(id.to_string(), num);
        }
        out
    }

    /// The abstract definition used by a numbering instance, following
    /// numbering-style links.
    fn abstract_of(&self, num_id: &str) -> Option<&str> {
        let mut id = self.nums.get(num_id)?.abstract_id.as_str();
        for _ in 0..4 {
            let Some(style) = self.style_links.get(id) else { break };
            let linked = self.num_styles.get(style)?;
            id = self.nums.get(linked)?.abstract_id.as_str();
        }
        Some(id)
    }

    /// The definition of one level.
    pub fn level(&self, num_id: &str, level: u8) -> Option<Level> {
        let num = self.nums.get(num_id)?;
        if let Some(lvl) = num.overrides.get(&level) {
            return Some(lvl.clone());
        }
        let abs = self.abstracts.get(self.abstract_of(num_id)?)?;
        abs.get(level as usize).cloned().filter(|l| !l.format.is_empty() || !l.text.is_empty())
    }

    /// Advances the counter for a paragraph and returns its list item.
    pub fn next(&mut self, num_id: &str, level: u8) -> Option<ListItem> {
        if num_id == "0" || level >= 9 {
            return None; // numbering removed, or a level Word does not have
        }
        let lvl = self.level(num_id, level)?;
        // Instances that override a start ("restart numbering") count on
        // their own; others continue the shared definition's count.
        let restarts = self.nums.get(num_id).is_some_and(|n| !n.start_overrides.is_empty());
        let key = if restarts { format!("num:{num_id}") } else { format!("abs:{}", self.abstract_of(num_id)?) };
        let starts: Vec<u32> = (0..9).map(|l| self.start(num_id, l)).collect();
        let counters = self.counters.entry(key).or_insert_with(|| vec![None; 9]);
        let i = level as usize;
        counters[i] = Some(match counters[i] {
            Some(n) => n.saturating_add(1).min(MAX_NUMBER),
            None => starts[i],
        });
        for deeper in counters.iter_mut().skip(i + 1) {
            *deeper = None;
        }
        // Unvisited parent levels count from their start.
        let numbers: Vec<u32> = (0..=i).map(|l| counters[l].unwrap_or(starts[l])).collect();
        let formats = (0..=level).map(|l| self.level(num_id, l).map(|l| l.format).unwrap_or_default()).collect();
        Some(ListItem {
            num_id: num_id.to_string(),
            level,
            format: lvl.format,
            text: lvl.text,
            number: numbers[i],
            numbers,
            formats,
            props: lvl.run,
        })
    }

    fn start(&self, num_id: &str, level: u8) -> u32 {
        let start = match self.nums.get(num_id).and_then(|n| n.start_overrides.get(&level)) {
            Some(start) => *start,
            None => self.level(num_id, level).map_or(1, |l| l.start),
        };
        start.min(MAX_NUMBER)
    }
}

fn parse_level(node: Node, theme: &Theme) -> Level {
    Level {
        format: node.w_val("numFmt").unwrap_or("decimal").to_string(),
        text: node.w_val("lvlText").unwrap_or("").to_string(),
        start: node.w_val("start").and_then(|v| v.parse().ok()).unwrap_or(1),
        par: node.child(W, "pPr").map(parse_ppr).unwrap_or_default(),
        run: node.child(W, "rPr").map(|n| parse_rpr(n, theme)).unwrap_or_default(),
    }
}

/// The largest list number written (Word's own limit is far lower in
/// practice); keeps letter and roman labels short.
const MAX_NUMBER: u32 = 32767;

/// Formats a number in a Word numbering format.
pub fn format_number(n: u32, format: &str) -> String {
    let n = n.min(MAX_NUMBER);
    match format {
        "lowerLetter" => letters(n).to_lowercase(),
        "upperLetter" => letters(n),
        "lowerRoman" => roman(n).to_lowercase(),
        "upperRoman" => roman(n),
        "decimalZero" => format!("{n:02}"),
        "none" | "bullet" => String::new(),
        _ => n.to_string(),
    }
}

/// The label Word shows for a list item, e.g. `1.` or `(a)` or `1.2`.
pub fn label(item: &ListItem) -> String {
    let mut out = String::new();
    let mut chars = item.text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%'
            && let Some(d) = chars.peek().and_then(|d| d.to_digit(10))
        {
            chars.next();
            let l = (d as usize).saturating_sub(1);
            if let (Some(n), Some(f)) = (item.numbers.get(l), item.formats.get(l)) {
                out.push_str(&format_number(*n, f));
            }
            continue;
        }
        out.push(c);
    }
    out
}

fn letters(mut n: u32) -> String {
    // Word repeats the letter: a..z, aa..zz.
    if n == 0 {
        return String::new();
    }
    n -= 1;
    let letter = (b'A' + (n % 26) as u8) as char;
    letter.to_string().repeat(n as usize / 26 + 1)
}

fn roman(mut n: u32) -> String {
    const TABLE: [(u32, &str); 13] = [
        (1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"),
        (50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I"),
    ];
    let mut out = String::new();
    for (value, symbol) in TABLE {
        while n >= value {
            out.push_str(symbol);
            n -= value;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(format_number(28, "lowerLetter"), "bb");
        assert_eq!(format_number(4, "upperRoman"), "IV");
        let item = ListItem {
            num_id: "1".into(),
            level: 1,
            format: "lowerLetter".into(),
            text: "%1.%2)".into(),
            number: 2,
            numbers: vec![3, 2],
            formats: vec!["decimal".into(), "lowerLetter".into()],
            props: RunProps::default(),
        };
        assert_eq!(label(&item), "3.b)");
    }
}
