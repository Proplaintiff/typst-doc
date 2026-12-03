//! Pictures, shapes and text boxes: DrawingML (`w:drawing`) and the older
//! VML (`w:pict`) that pleading templates still use for rules and line
//! numbers.

use std::collections::HashMap;

use roxmltree::Node;

use super::context::Ctx;
use super::ir::*;
use super::parse::parse_blocks;
use super::xml::*;

const PIC: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";

/// Default text box insets (DrawingML and VML): top, right, bottom, left.
const DEFAULT_INSETS: [f64; 4] = [3.6, 7.2, 3.6, 7.2];

/// Converts a `w:drawing`.
pub fn drawing(ctx: &mut Ctx, node: Node) -> Option<Inl> {
    if let Some(inline) = node.child(WP, "inline") {
        let (width, height) = extent(inline)?;
        let graphic = graphic_data(inline)?;
        return match content(ctx, graphic, width, height)? {
            FloatKind::Image(image) => Some(Inl::Image(image)),
            kind => Some(Inl::Float(Float { x: text_pos(0.0), y: text_pos(0.0), width, height, kind, behind: false })),
        };
    }
    let anchor = node.child(WP, "anchor")?;
    let (width, height) = extent(anchor)?;
    let graphic = graphic_data(anchor)?;
    let kind = content(ctx, graphic, width, height)?;
    let x = position(anchor.child(WP, "positionH"), true);
    let y = position(anchor.child(WP, "positionV"), false);
    let behind = anchor.attribute("behindDoc") == Some("1");
    Some(Inl::Float(Float { x, y, width, height, kind, behind }))
}

fn text_pos(offset: f64) -> Pos {
    Pos { from: Rel::Text, offset, align: None }
}

fn extent(node: Node) -> Option<(f64, f64)> {
    let ext = node.child(WP, "extent")?;
    Some((emus(ext.attribute("cx")?)?, emus(ext.attribute("cy")?)?))
}

fn graphic_data<'a, 'i>(node: Node<'a, 'i>) -> Option<Node<'a, 'i>> {
    node.child(A, "graphic")?.child(A, "graphicData")
}

fn position(node: Option<Node>, horizontal: bool) -> Pos {
    let Some(node) = node else { return text_pos(0.0) };
    let from = match node.attribute("relativeFrom").unwrap_or("") {
        "page" | "leftMargin" | "topMargin" | "outsideMargin" | "insideMargin" => Rel::Page,
        "margin" | "column" => Rel::Margin,
        "rightMargin" | "bottomMargin" => Rel::Page,
        _ => Rel::Text,
    };
    let offset = node.child(WP, "posOffset").and_then(|n| n.text()).and_then(emus).unwrap_or(0.0);
    let align = node.child(WP, "align").and_then(|n| n.text()).map(|a| {
        match a.trim() {
            "inside" => if horizontal { "left" } else { "top" },
            "outside" => if horizontal { "right" } else { "bottom" },
            other => other,
        }
        .to_string()
    });
    Pos { from, offset, align }
}

/// The content of `a:graphicData` sized `width` × `height`.
fn content(ctx: &mut Ctx, graphic: Node, width: f64, height: f64) -> Option<FloatKind> {
    if let Some(pic) = graphic.child(PIC, "pic") {
        return Some(FloatKind::Image(picture(ctx, pic, width, height)));
    }
    if let Some(shape) = graphic.child(WPS, "wsp") {
        return shape_kind(ctx, shape, width, height);
    }
    if let Some(group) = graphic.child(WPG, "wgp") {
        return Some(FloatKind::Group(group_children(ctx, group, width, height)));
    }
    ctx.warn("some drawings (charts, SmartArt) were skipped");
    None
}

fn picture(ctx: &mut Ctx, pic: Node, width: f64, height: f64) -> Image {
    let id = pic.descendants().find(|n| n.is(A, "blip")).and_then(|b| b.attribute((R, "embed")));
    let path = id.and_then(|id| ctx.media_path(id));
    Image { path, width, height }
}

/// A DrawingML shape: line, rectangle or text box.
fn shape_kind(ctx: &mut Ctx, shape: Node, width: f64, height: f64) -> Option<FloatKind> {
    let sppr = shape.child(WPS, "spPr");
    let geometry = sppr.and_then(|p| p.child(A, "prstGeom")).and_then(|g| g.attribute("prst")).unwrap_or("rect");
    let stroke = sppr.and_then(line_stroke);
    let fill = sppr.and_then(solid_fill);
    let xfrm = sppr.and_then(|p| p.child(A, "xfrm"));
    if matches!(geometry, "line" | "straightConnector1") || shape.child(WPS, "cNvCnPr").is_some() {
        let flip_h = xfrm.and_then(|x| x.attribute("flipH")) == Some("1");
        let flip_v = xfrm.and_then(|x| x.attribute("flipV")) == Some("1");
        let stroke = stroke.unwrap_or(Stroke { width: 0.75, color: None, double: false });
        let (dx, dy) = (if flip_h { -width } else { width }, if flip_v { -height } else { height });
        return Some(FloatKind::Line { dx, dy, stroke });
    }
    if geometry != "rect" && geometry != "roundRect" && shape.child(WPS, "txbx").is_none() {
        ctx.warn(format!("shapes of type \"{geometry}\" were drawn as rectangles"));
    }
    if let Some(content) = shape.child(WPS, "txbx").and_then(|t| t.child(W, "txbxContent")) {
        let blocks = parse_blocks(ctx, content);
        let inset = body_insets(shape.child(WPS, "bodyPr"));
        return Some(FloatKind::TextBox { blocks, inset, fill, stroke });
    }
    Some(FloatKind::Rect { fill, stroke })
}

fn body_insets(body: Option<Node>) -> [f64; 4] {
    let get = |name: &str, default: f64| body.and_then(|b| b.attribute(name)).and_then(emus).unwrap_or(default);
    [get("tIns", 3.6), get("rIns", 7.2), get("bIns", 3.6), get("lIns", 7.2)]
}

/// The outline of a shape (`a:ln`), unless it has none.
fn line_stroke(sppr: Node) -> Option<Stroke> {
    let ln = sppr.child(A, "ln")?;
    if ln.child(A, "noFill").is_some() {
        return None;
    }
    let width = ln.attribute("w").and_then(emus).unwrap_or(0.75);
    Some(Stroke { width: width.max(0.25), color: solid_fill(ln), double: false })
}

fn solid_fill(node: Node) -> Option<String> {
    let fill = node.child(A, "solidFill")?;
    fill.child(A, "srgbClr").and_then(|c| c.attribute("val")).and_then(hex_color).or_else(|| Some("000000".into()))
}

/// Children of a shape group, positioned within the group's box.
fn group_children(ctx: &mut Ctx, group: Node, width: f64, height: f64) -> Vec<Float> {
    let xfrm = group.child(WPG, "grpSpPr").and_then(|p| p.child(A, "xfrm"));
    let ch_off = xfrm.and_then(|x| x.child(A, "chOff"));
    let ch_ext = xfrm.and_then(|x| x.child(A, "chExt"));
    let num = |n: Option<Node>, a: &str| n.and_then(|n| n.attribute(a)).and_then(emus);
    let (ox, oy) = (num(ch_off, "x").unwrap_or(0.0), num(ch_off, "y").unwrap_or(0.0));
    let sx = num(ch_ext, "cx").filter(|w| *w > 0.0).map_or(1.0, |cw| width / cw);
    let sy = num(ch_ext, "cy").filter(|h| *h > 0.0).map_or(1.0, |ch| height / ch);

    let mut out = Vec::new();
    for child in group.elements() {
        let sppr = child.child(WPS, "spPr").or_else(|| child.child(PIC, "spPr")).or_else(|| child.child(WPG, "grpSpPr"));
        let Some(cx) = sppr.and_then(|p| p.child(A, "xfrm")) else { continue };
        let x = (num(cx.child(A, "off"), "x").unwrap_or(0.0) - ox) * sx;
        let y = (num(cx.child(A, "off"), "y").unwrap_or(0.0) - oy) * sy;
        let w = num(cx.child(A, "ext"), "cx").unwrap_or(0.0) * sx;
        let h = num(cx.child(A, "ext"), "cy").unwrap_or(0.0) * sy;
        let kind = if child.is(WPS, "wsp") {
            shape_kind(ctx, child, w, h)
        } else if child.is(PIC, "pic") {
            Some(FloatKind::Image(picture(ctx, child, w, h)))
        } else if child.is(WPG, "grpSp") {
            Some(FloatKind::Group(group_children(ctx, child, w, h)))
        } else {
            None
        };
        if let Some(kind) = kind {
            let pos = |offset| Pos { from: Rel::Text, offset, align: None };
            out.push(Float { x: pos(x), y: pos(y), width: w, height: h, kind, behind: false });
        }
    }
    out
}

/// Converts VML content of a `w:pict` or `w:object`.
pub fn vml(ctx: &mut Ctx, node: Node) -> Vec<Inl> {
    let mut out = Vec::new();
    for child in node.elements() {
        if child.tag_name().namespace() != Some(V) {
            continue;
        }
        if let Some(inline) = vml_shape(ctx, child) {
            out.push(inline);
        }
    }
    out
}

fn vml_shape(ctx: &mut Ctx, node: Node) -> Option<Inl> {
    let style = parse_style(node.attribute("style").unwrap_or(""));
    let absolute = style.get("position").is_some_and(|p| p == "absolute");
    let len = |key: &str| style.get(key).and_then(|v| css_length(v));
    let stroke = vml_stroke(node);
    let fill = vml_fill(node);

    let (kind, width, height, x0, y0) = match node.tag_name().name() {
        "line" => {
            let (x1, y1) = point(node.attribute("from").unwrap_or("0,0"));
            let (x2, y2) = point(node.attribute("to").unwrap_or("0,0"));
            let stroke = stroke.unwrap_or(Stroke { width: 0.75, color: None, double: false });
            let kind = FloatKind::Line { dx: x2 - x1, dy: y2 - y1, stroke };
            (kind, (x2 - x1).abs(), (y2 - y1).abs(), x1.min(x2) + len("margin-left").unwrap_or(0.0), y1.min(y2) + len("margin-top").unwrap_or(0.0))
        }
        "shape" | "rect" | "roundrect" | "oval" => {
            let width = len("width").unwrap_or(0.0);
            let height = len("height").unwrap_or(0.0);
            let x = len("margin-left").or_else(|| len("left")).unwrap_or(0.0);
            let y = len("margin-top").or_else(|| len("top")).unwrap_or(0.0);
            let kind = if let Some(content) = node.child(V, "textbox").and_then(|t| t.child(W, "txbxContent")) {
                let blocks = parse_blocks(ctx, content);
                let inset = node.child(V, "textbox").and_then(|t| t.attribute("inset")).map(vml_insets).unwrap_or(DEFAULT_INSETS);
                FloatKind::TextBox { blocks, inset, fill, stroke }
            } else if let Some(id) = node.child(V, "imagedata").and_then(|i| i.attribute((R, "id"))) {
                FloatKind::Image(Image { path: ctx.media_path(id), width, height })
            } else {
                FloatKind::Rect { fill, stroke }
            };
            (kind, width, height, x, y)
        }
        "group" => {
            ctx.warn("grouped VML shapes were skipped");
            return None;
        }
        _ => return None,
    };

    if !absolute {
        return match kind {
            FloatKind::Image(image) => Some(Inl::Image(image)),
            kind => Some(Inl::Float(Float { x: text_pos(0.0), y: text_pos(0.0), width, height, kind, behind: false })),
        };
    }
    let rel = |key: &str| match style.get(key).map(String::as_str) {
        Some("page") => Rel::Page,
        Some("margin") => Rel::Margin,
        _ => Rel::Text,
    };
    let align = |key: &str| style.get(key).filter(|a| a.as_str() != "absolute").cloned();
    let x = Pos { from: rel("mso-position-horizontal-relative"), offset: x0, align: align("mso-position-horizontal") };
    let y = Pos { from: rel("mso-position-vertical-relative"), offset: y0, align: align("mso-position-vertical") };
    let behind = style.get("z-index").is_some_and(|z| z.starts_with('-'));
    Some(Inl::Float(Float { x, y, width, height, kind, behind }))
}

fn parse_style(style: &str) -> HashMap<String, String> {
    style
        .split(';')
        .filter_map(|decl| {
            let (k, v) = decl.split_once(':')?;
            Some((k.trim().to_ascii_lowercase(), v.trim().to_string()))
        })
        .collect()
}

/// A CSS/VML length; unitless values are points... except `0`.
fn css_length(value: &str) -> Option<f64> {
    unit_points(value).or_else(|| value.trim().parse::<f64>().ok())
}

fn point(value: &str) -> (f64, f64) {
    let mut parts = value.split(',').map(|p| css_length(p).unwrap_or(0.0));
    (parts.next().unwrap_or(0.0), parts.next().unwrap_or(0.0))
}

fn vml_insets(value: &str) -> [f64; 4] {
    let parts: Vec<f64> = value.split(',').map(|p| css_length(p).unwrap_or(0.0)).collect();
    let get = |i: usize, d: f64| parts.get(i).copied().unwrap_or(d);
    // VML order: left, top, right, bottom.
    [get(1, 3.6), get(2, 7.2), get(3, 3.6), get(0, 7.2)]
}

fn vml_stroke(node: Node) -> Option<Stroke> {
    if matches!(node.attribute("stroked"), Some("f" | "false")) {
        return None;
    }
    let width = node.attribute("strokeweight").and_then(css_length).unwrap_or(0.75);
    let color = node.attribute("strokecolor").and_then(vml_color);
    Some(Stroke { width, color, double: false })
}

fn vml_fill(node: Node) -> Option<String> {
    if matches!(node.attribute("filled"), Some("f" | "false")) {
        return None;
    }
    node.attribute("fillcolor").and_then(vml_color)
}

/// VML colors: `#rgb`, `#rrggbb`, or `#rrggbb [index]`.
fn vml_color(value: &str) -> Option<String> {
    let v = value.split_whitespace().next()?.trim_start_matches('#');
    if v.len() == 3 && v.chars().all(|c| c.is_ascii_hexdigit()) {
        return Some(v.chars().flat_map(|c| [c, c]).collect::<String>().to_ascii_lowercase());
    }
    match v {
        "black" => Some("000000".into()),
        "white" => Some("ffffff".into()),
        _ => hex_color(v),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vml_values() {
        assert_eq!(point("-.05pt,0"), (-0.05, 0.0));
        assert_eq!(vml_color("#fc0"), Some("ffcc00".into()));
        let style = parse_style("position:absolute;margin-left:-43.2pt;width:36pt");
        assert_eq!(style.get("margin-left").and_then(|v| css_length(v)), Some(-43.2));
    }
}
