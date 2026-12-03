//! Inline output: formatted text, tabs, line breaks, fields, links, images
//! and footnotes.
//!
//! Typst has no tab stops. A tab is reproduced by putting the text before it
//! in a box that ends at the tab stop; for right and center stops at the end
//! of a line, flexible space pushes the rest to the margin.

use super::blocks::image_expr;
use super::syntax::{color, escape, pt, string};
use super::{Look, Writer};
use crate::import::ir::*;

/// Tab geometry of a paragraph, in points from the container's left edge.
pub struct Line {
    /// Where the first line and the following lines start.
    first_start: f64,
    next_start: f64,
    stops: Vec<TabStop>,
    default_tab: f64,
    /// The right edge of the text (0 when unknown).
    right: f64,
}

impl Line {
    pub fn new(look: &Look, stops: &[TabStop], default_tab: f64, width: f64) -> Self {
        let first_start = look.left + look.first;
        let mut stops: Vec<TabStop> = stops.iter().copied().filter(|s| s.kind != TabKind::Clear).collect();
        if look.first < 0.0 {
            // A hanging indent is an implicit tab stop on the first line.
            stops.push(TabStop { pos: look.left, kind: TabKind::Left });
            stops.sort_by(|a, b| a.pos.total_cmp(&b.pos));
        }
        Line {
            first_start,
            next_start: look.left,
            stops,
            default_tab: default_tab.max(1.0),
            right: if width > 0.0 { width - look.right } else { 0.0 },
        }
    }

    /// The first tab stop after `x`.
    fn next_stop(&self, x: f64) -> TabStop {
        if let Some(stop) = self.stops.iter().find(|s| s.pos > x + 0.01) {
            return *stop;
        }
        let pos = ((x + 0.01) / self.default_tab).floor() * self.default_tab + self.default_tab;
        TabStop { pos, kind: TabKind::Left }
    }
}

impl Writer<'_> {
    /// Writes inline content relative to the run formatting `base`.
    pub fn inlines(&mut self, inlines: &[Inl], base: &RunProps, line: &Line, line_start: bool) -> String {
        let mut out = String::new();
        let lines = split(inlines, |i| matches!(i, Inl::Break));
        for (n, items) in lines.iter().enumerate() {
            if n > 0 {
                out.push_str(" \\\n");
            }
            let start = if n == 0 { line.first_start } else { line.next_start };
            out.push_str(&self.line(items, base, line, start, line_start || n > 0));
        }
        out
    }

    /// One line (between breaks): segments separated by tabs.
    fn line(&mut self, items: &[&Inl], base: &RunProps, line: &Line, start: f64, line_start: bool) -> String {
        let segments = split_refs(items, |i| matches!(i, Inl::Tab { .. }));
        let tab_props: Vec<&RunProps> = items
            .iter()
            .filter_map(|i| match i {
                Inl::Tab { props } => Some(props),
                _ => None,
            })
            .collect();
        let mut out = Source::new(line_start);
        let mut x = start;
        let last = segments.len() - 1;
        for (i, segment) in segments.iter().enumerate() {
            if i == last {
                let text = self.segment(segment, base, out.at_start());
                out.raw(&text);
                break;
            }
            // Boxed segments start a content block: escape as at a line start.
            let text = self.segment(segment, base, true);
            let width = self.measure(segment);
            let stop = line.next_stop(x + width);
            let rest_last = i + 1 == last;
            // An underlined tab draws its underline across the gap.
            let fill = match tab_props.get(i).filter(|p| p.underline == Some(true)) {
                Some(p) => format!(
                    "#box(width: 1fr, outset: (bottom: {}), stroke: (bottom: {}))",
                    pt(p.size_pt() * 0.12),
                    pt((p.size_pt() * 0.05).max(0.5))
                ),
                None => "#h(1fr)".into(),
            };
            match stop.kind {
                TabKind::Right | TabKind::Center | TabKind::Decimal if rest_last && line.right > 0.0 => {
                    // The rest of the line ends (or centers) at the stop.
                    out.raw(&text);
                    out.code(&fill);
                    let tail_width = self.measure(&segments[last]);
                    let after = match stop.kind {
                        TabKind::Center => line.right - stop.pos - tail_width / 2.0,
                        _ => line.right - stop.pos,
                    };
                    let tail = self.segment(&segments[last], base, false);
                    out.raw(&tail);
                    if after > 0.5 {
                        out.code(&format!("#h({})", pt(after)));
                    }
                    return out.finish();
                }
                _ => {
                    let target = match stop.kind {
                        TabKind::Right | TabKind::Decimal => stop.pos - self.measure(&segments[i + 1]),
                        TabKind::Center => stop.pos - self.measure(&segments[i + 1]) / 2.0,
                        _ => stop.pos,
                    };
                    let w = (target - x).max(width);
                    let fill = if fill.starts_with("#box") { fill.as_str() } else { "" };
                    out.code(&format!("#box(width: {})[{}{fill}]", pt(w), text));
                    x += w;
                }
            }
        }
        out.finish()
    }

    /// Inline items without breaks or tabs.
    fn segment(&mut self, items: &[&Inl], base: &RunProps, line_start: bool) -> String {
        let merged = merge_runs(items, base);
        let items: Vec<&Inl> = merged.iter().collect();
        let items = items.as_slice();
        let mut out = Source::new(line_start);
        for (i, item) in items.iter().enumerate() {
            match item {
                Inl::Text { text, props } => {
                    let next = items.get(i + 1).and_then(|n| match n {
                        Inl::Text { text, .. } => text.chars().next(),
                        _ => Some('#'),
                    });
                    let prev = out.last_char();
                    let at_start = out.at_start();
                    out.raw_text(&format_text(text, props, base, prev, next, at_start));
                }
                Inl::Field { kind, props } => {
                    let expr = match kind {
                        FieldKind::Page => "context counter(page).display()",
                        FieldKind::NumPages => "context counter(page).final().first()",
                    };
                    let args = text_args(props, base);
                    if args.is_empty() {
                        out.code(&format!("#{expr}"));
                    } else {
                        out.code(&format!("#text({})[#{expr}]", args.join(", ")));
                    }
                }
                Inl::Image(image) => out.code(&format!("#box({})", image_expr(image))),
                Inl::Footnote(blocks) => {
                    let body = self.blocks(blocks, 0.0, false);
                    let body = body.trim();
                    out.code(&format!("#footnote[{body}]"));
                }
                Inl::Link { url, inlines } => {
                    let refs: Vec<&Inl> = inlines.iter().collect();
                    let inner = self.segment(&refs, base, true);
                    out.code(&format!("#link({})[{inner}]", string(url)));
                }
                Inl::Float(_) | Inl::Break | Inl::Tab { .. } | Inl::PageBreak | Inl::ColumnBreak => {}
            }
        }
        out.finish()
    }
}

/// Builds markup, guarding embedded expressions: text directly after code
/// that starts with `.`, `(` or `[` would continue the expression.
struct Source {
    out: String,
    after_code: bool,
    line_start: bool,
}

impl Source {
    fn new(line_start: bool) -> Self {
        Self { out: String::new(), after_code: false, line_start }
    }

    fn at_start(&self) -> bool {
        self.line_start && self.out.is_empty()
    }

    fn last_char(&self) -> Option<char> {
        self.out.chars().last()
    }

    fn code(&mut self, code: &str) {
        self.out.push_str(code);
        self.after_code = true;
    }

    /// Already-built markup (a nested segment).
    fn raw(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.guard(text);
        self.out.push_str(text);
        self.after_code = text.ends_with(']') || text.ends_with(')');
    }

    fn raw_text(&mut self, text: &str) {
        self.raw(text);
    }

    fn guard(&mut self, text: &str) {
        if self.after_code && text.starts_with(['.', '(', '[']) {
            self.out.push(';');
        }
    }

    fn finish(self) -> String {
        self.out
    }
}

/// Formatted text: escaped, wrapped in markup or function calls for every
/// property that differs from `base`. Spaces at the edges stay outside.
fn format_text(text: &str, props: &RunProps, base: &RunProps, prev: Option<char>, next: Option<char>, line_start: bool) -> String {
    if text.is_empty() {
        return String::new();
    }
    let inner = text.trim_matches(' ');
    let lead = text.len() - text.trim_start_matches(' ').len();
    let trail = if inner.is_empty() { 0 } else { text.len() - text.trim_end_matches(' ').len() };
    let mut out = escape(&" ".repeat(lead), line_start);
    if inner.is_empty() {
        return out;
    }
    let mut args = text_args(props, base);
    if !props.is_bold() && base.is_bold() {
        args.push("weight: \"regular\"".into());
    }
    if !props.is_italic() && base.is_italic() {
        args.push("style: \"normal\"".into());
    }
    // Text at the start of a content block is at a markup line start.
    let differs = look_key(props, base) != look_key(base, base);
    let mut body = escape(inner, differs || (line_start && lead == 0));
    let mut wrapped = false;
    let mut wrap = |name: &str, body: &mut String| {
        *body = format!("#{name}[{body}]");
        wrapped = true;
    };
    if props.caps == Some(true) && base.caps != Some(true) {
        wrap("upper", &mut body);
    }
    if props.small_caps == Some(true) && base.small_caps != Some(true) {
        wrap("smallcaps", &mut body);
    }
    match props.vert {
        Some(Vert::Super) if base.vert != Some(Vert::Super) => wrap("super", &mut body),
        Some(Vert::Sub) if base.vert != Some(Vert::Sub) => wrap("sub", &mut body),
        _ => {}
    }
    if props.underline == Some(true) && base.underline != Some(true) {
        wrap("underline", &mut body);
    }
    if props.strike == Some(true) && base.strike != Some(true) {
        wrap("strike", &mut body);
    }
    if let Some(h) = props.highlight.as_ref().filter(|h| base.highlight.as_ref() != Some(*h)) {
        body = format!("#highlight(fill: {})[{body}]", color(h));
        wrapped = true;
    }
    let bold = props.is_bold() && !base.is_bold();
    let italic = props.is_italic() && !base.is_italic();
    // Markup emphasis needs word boundaries around it.
    let boundary = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    let markup_ok = args.is_empty() && boundary(if lead > 0 { Some(' ') } else { prev }) && boundary(if trail > 0 { Some(' ') } else { next });
    if italic {
        body = if markup_ok && !wrapped { format!("_{body}_") } else { format!("#emph[{body}]") };
        wrapped = true;
    }
    if bold {
        body = if markup_ok && (!wrapped || body.starts_with('_')) { format!("*{body}*") } else { format!("#strong[{body}]") };
        wrapped = true;
    }
    if !args.is_empty() {
        body = format!("#text({})[{body}]", args.join(", "));
    }
    let _ = wrapped;
    out.push_str(&body);
    out.push_str(&escape(&" ".repeat(trail), false));
    out
}

/// `text` arguments for font, size, color and tracking that differ from
/// `base`.
pub fn text_args(props: &RunProps, base: &RunProps) -> Vec<String> {
    let mut args = Vec::new();
    if let Some(font) = &props.font
        && base.font.as_ref() != Some(font)
    {
        args.push(format!("font: {}", string(font)));
    }
    if (props.size_pt() - base.size_pt()).abs() > 0.01 {
        args.push(format!("size: {}", pt(props.size_pt())));
    }
    let black = |c: &Option<String>| c.clone().unwrap_or_else(|| "000000".into());
    if black(&props.color) != black(&base.color) {
        args.push(format!("fill: {}", color(&black(&props.color))));
    }
    if let Some(spacing) = props.spacing.filter(|s| s.abs() > 0.01 && base.spacing != Some(*s)) {
        args.push(format!("tracking: {}", pt(spacing)));
    }
    args
}

/// Merges adjacent text runs that would be written identically.
fn merge_runs(items: &[&Inl], base: &RunProps) -> Vec<Inl> {
    let mut out: Vec<Inl> = Vec::new();
    for item in items {
        if let Inl::Text { text, props } = item
            && let Some(Inl::Text { text: prev, props: prev_props }) = out.last_mut()
            && (look_key(prev_props, base) == look_key(props, base) || invisible_space(text, props))
        {
            prev.push_str(text);
            continue;
        }
        out.push((*item).clone());
    }
    // A plain space run before text takes that text's formatting.
    let mut i = 0;
    while i + 1 < out.len() {
        if let (Inl::Text { text, props }, Inl::Text { .. }) = (&out[i], &out[i + 1])
            && invisible_space(text, props)
        {
            let space = text.clone();
            out.remove(i);
            if let Inl::Text { text, .. } = &mut out[i] {
                text.insert_str(0, &space);
            }
            continue;
        }
        i += 1;
    }
    out
}

/// Spaces whose formatting does not show (no underline, strike or
/// highlight).
fn invisible_space(text: &str, props: &RunProps) -> bool {
    !text.is_empty()
        && text.chars().all(|c| c == ' ')
        && props.underline != Some(true)
        && props.strike != Some(true)
        && props.highlight.is_none()
}

/// What [`format_text`] writes for a run, as a comparable key.
fn look_key(props: &RunProps, base: &RunProps) -> (Vec<String>, [bool; 7], Option<Vert>, Option<String>) {
    let on = |v: Option<bool>| v == Some(true);
    (
        text_args(props, base),
        [props.is_bold(), props.is_italic(), on(props.underline), on(props.strike), on(props.caps), on(props.small_caps), on(props.hidden)],
        props.vert.filter(|v| *v != Vert::Baseline),
        props.highlight.clone(),
    )
}

/// Splits items at separators matching `is_sep` (dropping them).
fn split(items: &[Inl], is_sep: impl Fn(&Inl) -> bool) -> Vec<Vec<&Inl>> {
    let mut out = vec![Vec::new()];
    for item in items {
        if is_sep(item) {
            out.push(Vec::new());
        } else {
            out.last_mut().unwrap().push(item);
        }
    }
    out
}

fn split_refs<'a>(items: &[&'a Inl], is_sep: impl Fn(&Inl) -> bool) -> Vec<Vec<&'a Inl>> {
    let mut out = vec![Vec::new()];
    for item in items {
        if is_sep(item) {
            out.push(Vec::new());
        } else {
            out.last_mut().unwrap().push(*item);
        }
    }
    out
}

impl Writer<'_> {
/// The width of inline items (from the fonts if available), used to choose
/// tab stops.
fn measure(&self, items: &[&Inl]) -> f64 {
    let mut width = 0.0;
    for item in items {
        match item {
            Inl::Text { text, props } => {
                let size = props.size_pt();
                let font = props.font.as_deref().unwrap_or("Times New Roman");
                let shown = if props.caps == Some(true) { text.to_uppercase() } else { text.clone() };
                if let Some(em) = self.metrics.width(font, props.is_bold(), props.is_italic(), &shown) {
                    width += em * size;
                    continue;
                }
                let factor = if props.is_bold() { 1.08 } else { 1.0 };
                for c in text.chars() {
                    let em = match c {
                        ' ' => 0.25,
                        'i' | 'j' | 'l' | 'I' | '.' | ',' | ':' | ';' | '\'' | '!' | '|' => 0.28,
                        'm' | 'w' | 'M' | 'W' => 0.85,
                        c if c.is_uppercase() => 0.68,
                        c if c.is_ascii_digit() => 0.5,
                        _ => 0.46,
                    };
                    width += em * size * factor;
                }
            }
            Inl::Image(image) => width += image.width,
            Inl::Field { props, .. } => width += props.size_pt(),
            Inl::Link { inlines, .. } => width += self.measure(&inlines.iter().collect::<Vec<_>>()),
            _ => {}
        }
    }
    width
}
}
