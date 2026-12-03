//! XML helpers for WordprocessingML: namespaces, element lookup and the
//! value encodings Word uses (on/off flags, twips, half-points, EMUs).

use roxmltree::Node;

pub const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
pub const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub const WP: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
pub const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
pub const WPS: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";
pub const WPG: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingGroup";
pub const V: &str = "urn:schemas-microsoft-com:vml";
pub const MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
pub const PKG_RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

/// The deepest element nesting accepted. Real documents stay far below;
/// the XML parser recurses per level and would overflow the stack.
const MAX_XML_DEPTH: usize = 400;

/// Parses an XML part, refusing pathologically nested input.
pub fn parse(text: &str) -> Result<roxmltree::Document<'_>, String> {
    if nesting_depth(text) > MAX_XML_DEPTH {
        return Err("XML nested too deeply".into());
    }
    roxmltree::Document::parse(text).map_err(|err| err.to_string())
}

/// The maximum element depth of XML text (an upper bound: a rough scan
/// that skips comments, CDATA, declarations and processing instructions).
fn nesting_depth(text: &str) -> usize {
    let bytes = text.as_bytes();
    let (mut depth, mut max, mut i) = (0usize, 0usize, 0usize);
    while let Some(offset) = bytes[i..].iter().position(|&b| b == b'<') {
        i += offset + 1;
        match bytes.get(i) {
            Some(b'/') => depth = depth.saturating_sub(1),
            Some(b'!' | b'?') => {
                // Skip to the matching end of comments and CDATA.
                let end = if text[i..].starts_with("!--") {
                    "-->"
                } else if text[i..].starts_with("![CDATA[") {
                    "]]>"
                } else {
                    ">"
                };
                match text[i..].find(end) {
                    Some(e) => i += e + end.len(),
                    None => break,
                }
                continue;
            }
            Some(_) => {
                let close = bytes[i..].iter().position(|&b| b == b'>').map_or(bytes.len(), |p| i + p);
                if close > 0 && bytes.get(close - 1) != Some(&b'/') {
                    depth += 1;
                    max = max.max(depth);
                }
                i = close;
            }
            None => break,
        }
    }
    max
}

/// Convenience lookups on XML nodes.
pub trait NodeExt<'a, 'i: 'a> {
    /// Whether this is the element `ns:name`.
    fn is(&self, ns: &str, name: &str) -> bool;
    /// The first child element `ns:name`.
    fn child(&self, ns: &str, name: &str) -> Option<Node<'a, 'i>>;
    /// All child elements `ns:name`.
    fn children_named(&self, ns: &'static str, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>>;
    /// All child elements.
    fn elements(&self) -> impl Iterator<Item = Node<'a, 'i>>;
    /// The attribute `w:name`.
    fn w_attr(&self, name: &str) -> Option<&'a str>;
    /// The `w:val` attribute of child `w:name`.
    fn w_val(&self, name: &str) -> Option<&'a str>;
}

impl<'a, 'i: 'a> NodeExt<'a, 'i> for Node<'a, 'i> {
    fn is(&self, ns: &str, name: &str) -> bool {
        self.is_element() && self.tag_name().name() == name && self.tag_name().namespace() == Some(ns)
    }

    fn child(&self, ns: &str, name: &str) -> Option<Node<'a, 'i>> {
        self.children().find(|c| c.is(ns, name))
    }

    fn children_named(&self, ns: &'static str, name: &'static str) -> impl Iterator<Item = Node<'a, 'i>> {
        self.children().filter(move |c| c.is(ns, name))
    }

    fn elements(&self) -> impl Iterator<Item = Node<'a, 'i>> {
        self.children().filter(|c| c.is_element())
    }

    fn w_attr(&self, name: &str) -> Option<&'a str> {
        self.attribute((W, name))
    }

    fn w_val(&self, name: &str) -> Option<&'a str> {
        self.child(W, name)?.w_attr("val")
    }
}

/// Reads an on/off property such as `<w:b/>` or `<w:b w:val="0"/>`.
pub fn on_off(node: Option<Node>) -> Option<bool> {
    let node = node?;
    Some(!matches!(node.w_attr("val"), Some("0" | "false" | "off" | "none")))
}

/// Parses a number that may carry a unit suffix (strict OOXML allows
/// `"1in"`, `"12pt"`...). Unitless values are returned as is.
/// Values beyond ±10⁹ (or not finite) are rejected: no real document has
/// them, and they would break layout arithmetic.
pub fn number(value: &str) -> Option<f64> {
    let value = value.trim();
    let units = ["pt", "in", "cm", "mm", "pc", "pi", "px"];
    let digits = units.iter().find_map(|u| value.strip_suffix(u)).unwrap_or(value);
    let n: f64 = digits.trim().parse().ok()?;
    (n.is_finite() && n.abs() < 1e9).then_some(n)
}

/// A length in twentieths of a point, as points.
pub fn twips(value: &str) -> Option<f64> {
    let v = value.trim();
    match unit_points(v) {
        Some(points) => Some(points),
        None => Some(number(v)? / 20.0),
    }
}

/// A length in EMUs, as points.
pub fn emus(value: &str) -> Option<f64> {
    Some(number(value)? / 12700.0)
}

/// Parses an explicit length with a unit into points, if it has one.
pub fn unit_points(value: &str) -> Option<f64> {
    let value = value.trim();
    let units = [("pt", 1.0), ("in", 72.0), ("cm", 72.0 / 2.54), ("mm", 72.0 / 25.4), ("pc", 12.0), ("pi", 12.0), ("px", 0.75)];
    for (suffix, factor) in units {
        if let Some(n) = value.strip_suffix(suffix) {
            return n.trim().parse::<f64>().ok().filter(|n| n.is_finite() && n.abs() < 1e9).map(|n| n * factor);
        }
    }
    None
}

/// The `w:<name>` attribute of `node` read as twips.
pub fn twips_attr(node: Node, name: &str) -> Option<f64> {
    twips(node.w_attr(name)?)
}

/// A hex color like `FF0000`, or `None` for `auto` and invalid values.
pub fn hex_color(value: &str) -> Option<String> {
    let v = value.trim().trim_start_matches('#');
    (v.len() == 6 && v.chars().all(|c| c.is_ascii_hexdigit())).then(|| v.to_ascii_lowercase())
}

/// Word's named highlight colors.
pub fn highlight_color(name: &str) -> Option<&'static str> {
    Some(match name {
        "yellow" => "ffff00",
        "green" => "00ff00",
        "cyan" => "00ffff",
        "magenta" => "ff00ff",
        "blue" => "0000ff",
        "red" => "ff0000",
        "darkBlue" => "000080",
        "darkCyan" => "008080",
        "darkGreen" => "008000",
        "darkMagenta" => "800080",
        "darkRed" => "800000",
        "darkYellow" => "808000",
        "darkGray" => "808080",
        "lightGray" => "c0c0c0",
        "black" => "000000",
        "white" => "ffffff",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nesting() {
        assert_eq!(nesting_depth("<a><b/><c><d>x</d></c><!-- <e><e> --></a>"), 3);
        assert!(parse(&format!("{}{}", "<a>".repeat(5000), "</a>".repeat(5000))).is_err());
    }

    #[test]
    fn lengths() {
        assert_eq!(twips("1440"), Some(72.0));
        assert_eq!(twips("1in"), Some(72.0));
        assert_eq!(emus("12700"), Some(1.0));
        assert_eq!(hex_color("auto"), None);
        assert_eq!(hex_color("FF00aa").as_deref(), Some("ff00aa"));
    }
}
