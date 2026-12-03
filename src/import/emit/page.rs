//! Page setup, headers, footers and page-anchored drawings.
//!
//! Word positions a header from the top of the page (header distance) and a
//! footer from the bottom; Typst lays them out inside the margins. Headers
//! and footers here fill their margin and are inset by Word's distances.
//! Drawings anchored in a header or footer (rules, line numbers, logos) go
//! into the page background at their absolute page position.

use std::fmt::Write;

use super::Writer;
use super::syntax::pt;
use crate::import::ir::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Marginal {
    Header,
    Footer,
}

impl Writer<'_> {
    /// The `#set page(..)` rule for a section.
    pub fn page_rule(&mut self, section: &Section, even_odd: bool) -> String {
        let p = section.page.clone();
        self.page = p.clone();
        let mut args = vec![
            format!("width: {}", pt(p.width)),
            format!("height: {}", pt(p.height)),
            format!(
                "margin: (top: {}, bottom: {}, left: {}, right: {})",
                pt(p.top),
                pt(p.bottom),
                pt(p.left),
                pt(p.right)
            ),
        ];
        let header = self.marginal(&section.header, Marginal::Header, even_odd, section.title_page);
        let footer = self.marginal(&section.footer, Marginal::Footer, even_odd, section.title_page);
        let background = self.background(section, even_odd);
        args.push("header-ascent: 0pt".into());
        args.push("footer-descent: 0pt".into());
        args.push(format!("header: {}", header.unwrap_or_else(|| "none".into())));
        args.push(format!("footer: {}", footer.unwrap_or_else(|| "none".into())));
        args.push(format!("background: {}", background.unwrap_or_else(|| "none".into())));
        let mut out = String::from("#set page(\n");
        for arg in args {
            let _ = writeln!(out, "  {arg},");
        }
        out.push_str(")\n");
        out
    }

    /// What starts section `next` after `prev`.
    pub fn section_start(&mut self, prev: &Section, next: &Section, even_odd: bool) -> String {
        let geometry = |p: &PageSetup| (p.width, p.height, p.top, p.bottom, p.left, p.right, p.header, p.footer);
        let same = geometry(&prev.page) == geometry(&next.page)
            && prev.header == next.header
            && prev.footer == next.footer
            && prev.title_page == next.title_page
            && !next.title_page;
        if next.start == SectionStart::Continuous {
            // Continuous sections share the page; their margins are applied
            // by the caller as padding.
            return String::new();
        }
        if same {
            return match next.start {
                SectionStart::Continuous => String::new(),
                SectionStart::OddPage => "#pagebreak(to: \"odd\")\n\n".into(),
                SectionStart::EvenPage => "#pagebreak(to: \"even\")\n\n".into(),
                SectionStart::NextPage => "#pagebreak()\n\n".into(),
            };
        }
        // A page set rule starts a new page by itself.
        format!("\n{}\n", self.page_rule(next, even_odd))
    }

    /// The header or footer argument, choosing between page variants.
    fn marginal(&mut self, furniture: &Furniture, kind: Marginal, even_odd: bool, title_page: bool) -> Option<String> {
        let variant = |w: &mut Self, blocks: &Option<Vec<Blk>>| -> Option<String> {
            let blocks = strip_floats(blocks.as_ref()?);
            if blocks.iter().all(|b| matches!(b, Blk::Par(p) if p.is_empty())) {
                return None;
            }
            let width = w.page.width - w.page.left - w.page.right;
            let body = w.blocks(&blocks, width, false);
            // Placed, so that content taller than the margin grows into the
            // page (as in Word) instead of breaking.
            let (inset, align) = match kind {
                Marginal::Header => (format!("(top: {})", pt(w.page.header)), "top"),
                Marginal::Footer => (format!("(bottom: {})", pt(w.page.footer)), "bottom"),
            };
            Some(format!("place({align} + left, block(width: 100%, inset: {inset})[\n{}])", indent(&body)))
        };
        let default = variant(self, &furniture.default);
        let has_first = title_page && furniture.first.is_some();
        let first = if has_first { variant(self, &furniture.first) } else { None };
        let even = if even_odd { variant(self, &furniture.even) } else { None };
        choose(default, first, even, has_first, even_odd && furniture.even.is_some())
    }

    /// Drawings anchored in the header and footer, at page positions.
    fn background(&mut self, section: &Section, even_odd: bool) -> Option<String> {
        let variant = |w: &mut Self, header: &Option<Vec<Blk>>, footer: &Option<Vec<Blk>>| -> Option<String> {
            let mut out = String::new();
            for (blocks, kind) in [(header, Marginal::Header), (footer, Marginal::Footer)] {
                let Some(blocks) = blocks else { continue };
                for float in collect_floats(blocks) {
                    let (x, y) = w.absolute(float, kind);
                    let content = w.float_content(float);
                    let _ = writeln!(out, "  #place(top + left, dx: {}, dy: {}, {content})", pt(x), pt(y));
                }
            }
            (!out.is_empty()).then(|| format!("[\n{out}]"))
        };
        let (h, f) = (&section.header, &section.footer);
        let default = variant(self, &h.default, &f.default);
        let has_first = section.title_page && (h.first.is_some() || f.first.is_some());
        let first = if has_first {
            variant(self, h.first.as_ref().map_or(&h.default, |_| &h.first), f.first.as_ref().map_or(&f.default, |_| &f.first))
        } else {
            None
        };
        let has_even = even_odd && (h.even.is_some() || f.even.is_some());
        let even = if has_even {
            variant(self, h.even.as_ref().map_or(&h.default, |_| &h.even), f.even.as_ref().map_or(&f.default, |_| &f.even))
        } else {
            None
        };
        choose(default, first, even, has_first, has_even)
    }

    /// The absolute page position of a drawing anchored in a header or
    /// footer.
    fn absolute(&self, float: &Float, kind: Marginal) -> (f64, f64) {
        let p = &self.page;
        let aligned = |a: &str, extent: f64, size: f64| match a {
            "center" => (extent - size) / 2.0,
            "right" | "bottom" => extent - size,
            _ => 0.0,
        };
        let x = match (&float.x.align, float.x.from) {
            (Some(a), Rel::Page) => aligned(a, p.width, float.width),
            (Some(a), _) => p.left + aligned(a, p.width - p.left - p.right, float.width),
            (None, Rel::Page) => float.x.offset,
            (None, _) => p.left + float.x.offset,
        };
        let y = match (&float.y.align, float.y.from) {
            (Some(a), Rel::Page) => aligned(a, p.height, float.height),
            (Some(a), _) => p.top + aligned(a, p.height - p.top - p.bottom, float.height),
            (None, Rel::Page) => float.y.offset,
            (None, Rel::Margin) => p.top + float.y.offset,
            // Relative to the header or footer paragraph.
            (None, Rel::Text) => match kind {
                Marginal::Header => p.header + float.y.offset,
                Marginal::Footer => p.height - p.footer + float.y.offset,
            },
        };
        (x, y)
    }
}

/// Picks between default, first-page and even-page variants.
fn choose(default: Option<String>, first: Option<String>, even: Option<String>, has_first: bool, has_even: bool) -> Option<String> {
    if !has_first && !has_even {
        return default;
    }
    if default.is_none() && first.is_none() && even.is_none() {
        return None;
    }
    let show = |v: &Option<String>| v.clone().unwrap_or_else(|| "none".into());
    let mut out = String::from("context {\n  let n = here().page()\n");
    if has_first {
        // The first page of a section: one with a section marker on it.
        let _ = writeln!(out, "  if query(<docx-section>).any(m => m.location().page() == n) {{ {} }}", show(&first));
        out.push_str("  else ");
    } else {
        out.push_str("  ");
    }
    if has_even {
        let _ = writeln!(out, "if calc.even(n) {{ {} }}", show(&even));
        out.push_str("  else ");
    }
    let _ = writeln!(out, "{{ {} }}", show(&default));
    out.push('}');
    Some(out)
}

/// Header or footer blocks without their anchored drawings.
fn strip_floats(blocks: &[Blk]) -> Vec<Blk> {
    blocks
        .iter()
        .map(|block| match block {
            Blk::Par(par) => {
                let mut par = par.clone();
                par.inlines.retain(|i| !matches!(i, Inl::Float(_)));
                Blk::Par(par)
            }
            other => other.clone(),
        })
        .collect()
}

fn collect_floats(blocks: &[Blk]) -> Vec<&Float> {
    let mut out = Vec::new();
    for block in blocks {
        if let Blk::Par(par) = block {
            for inline in &par.inlines {
                if let Inl::Float(float) = inline {
                    out.push(float);
                }
            }
        }
    }
    out
}

fn indent(source: &str) -> String {
    let mut out = String::new();
    for line in source.trim_end().lines() {
        if !line.is_empty() {
            out.push_str("    ");
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}
