//! Typst source syntax: numbers, strings and markup escaping.

/// A length in points, e.g. `12pt` or `0.5pt`.
pub fn pt(value: f64) -> String {
    format!("{}pt", num(value))
}

/// A length in em.
pub fn em(value: f64) -> String {
    format!("{}em", num(value))
}

/// A number with at most three decimals and no trailing zeros.
pub fn num(value: f64) -> String {
    let rounded = (value * 1000.0).round() / 1000.0;
    let rounded = if rounded == 0.0 { 0.0 } else { rounded };
    let s = format!("{rounded:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.to_string()
}

/// A string literal.
pub fn string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A color, e.g. `rgb("#ff0000")`.
pub fn color(hex: &str) -> String {
    format!("rgb(\"#{hex}\")")
}

/// Escapes text for markup. `line_start` tells whether the text begins a
/// source line, where `=`, `-`, `+`, `/` and `1.` would start headings,
/// lists and term lists.
pub fn escape(text: &str, line_start: bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut at_start = line_start;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match c {
            '\\' | '#' | '*' | '_' | '`' | '$' | '@' | '<' | '>' | '[' | ']' | '~' | '"' | '\'' => {
                out.push('\\');
                out.push(c);
            }
            '/' if matches!(next, Some('/' | '*')) || (at_start && next == Some(' ')) => out.push_str("\\/"),
            '-' if matches!(next, Some('-' | '?')) || at_start => out.push_str("\\-"),
            '.' if next == Some('.') && chars.get(i + 2) == Some(&'.') => out.push_str("\\."),
            '=' | '+' if at_start => {
                out.push('\\');
                out.push(c);
            }
            ' ' => {
                // Markup collapses spaces: keep extra ones as non-breaking.
                let run = chars[i..].iter().take_while(|&&c| c == ' ').count();
                if at_start {
                    out.push_str(&"~".repeat(run));
                } else {
                    out.push(' ');
                    out.push_str(&"~".repeat(run - 1));
                }
                i += run;
                at_start = false;
                continue;
            }
            // Every character Typst treats as a line break.
            '\n' | '\r' | '\u{2028}' | '\u{2029}' | '\u{85}' | '\u{b}' | '\u{c}' => out.push(' '),
            c if at_start && c.is_ascii_digit() => {
                // `1.` at the start of a line would be a numbered list item.
                let digits = chars[i..].iter().take_while(|c| c.is_ascii_digit()).count();
                out.extend(&chars[i..i + digits]);
                i += digits;
                if chars.get(i) == Some(&'.') {
                    out.push_str("\\.");
                    i += 1;
                }
                at_start = false;
                continue;
            }
            c => out.push(c),
        }
        at_start = false;
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(num(12.0), "12");
        assert_eq!(num(0.5), "0.5");
        assert_eq!(num(-0.0001), "0");
        assert_eq!(pt(13.8), "13.8pt");
    }

    #[test]
    fn escapes_markup() {
        assert_eq!(escape("a*b_c #x", false), "a\\*b\\_c \\#x");
        assert_eq!(escape("= Title", true), "\\= Title");
        assert_eq!(escape("1. Item", true), "1\\. Item");
        assert_eq!(escape("a -- b", false), "a \\-- b");
        assert_eq!(escape("a   b", false), "a ~~b");
        assert_eq!(escape("http://x", false), "http:\\//x");
        assert_eq!(escape("\"quoted\"", false), "\\\"quoted\\\"");
    }
}
