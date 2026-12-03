//! DrawingML: page-anchored shapes and text boxes, and inline pictures.

use std::fmt::Write;

use super::Ctx;
use super::body::write_inline;
use crate::model::{Border, Drawing, Inline, Picture, Rgb};
use crate::units::{emu, twips};

const WPS_URI: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";
const PIC_URI: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";

/// Writes a `w:drawing` anchored to the page. Page furniture goes `behind`
/// the text and is locked; body drawings sit in front, so they are easy to
/// select and edit.
pub fn write_anchor(ctx: &mut Ctx, out: &mut String, drawing: &Drawing, behind: bool) {
    let (x, y, w, h) = bounds(drawing);
    let id = ctx.next_id();
    let _ = write!(
        out,
        concat!(
            r#"<w:drawing><wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" "#,
            r#"relativeHeight="{id}" behindDoc="{behind}" locked="{behind}" layoutInCell="1" allowOverlap="1">"#,
            r#"<wp:simplePos x="0" y="0"/>"#,
            r#"<wp:positionH relativeFrom="page"><wp:posOffset>{x}</wp:posOffset></wp:positionH>"#,
            r#"<wp:positionV relativeFrom="page"><wp:posOffset>{y}</wp:posOffset></wp:positionV>"#,
            r#"<wp:extent cx="{w}" cy="{h}"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:wrapNone/>"#,
            r#"<wp:docPr id="{id}" name="Shape {id}"/><wp:cNvGraphicFramePr/>"#,
        ),
        id = id,
        behind = u8::from(behind),
        x = emu(x),
        y = emu(y),
        w = emu(w),
        h = emu(h),
    );
    match drawing {
        Drawing::Picture { picture, .. } => write_pic_graphic(out, picture, id),
        _ => {
            let _ = write!(out, r#"<a:graphic><a:graphicData uri="{WPS_URI}">"#);
            write_shape(ctx, out, drawing);
            out.push_str("</a:graphicData></a:graphic>");
        }
    }
    out.push_str("</wp:anchor></w:drawing>");
}

/// The bounding box of a drawing as (x, y, width, height).
fn bounds(drawing: &Drawing) -> (f64, f64, f64, f64) {
    match *drawing {
        Drawing::Line { x1, y1, x2, y2, .. } => {
            (x1.min(x2), y1.min(y2), (x2 - x1).abs(), (y2 - y1).abs())
        }
        Drawing::Rect { x, y, width, height, .. } => (x, y, width, height),
        Drawing::TextBox { x, y, width, height, .. } => (x, y, width, height),
        Drawing::Picture { x, y, picture } => (x, y, picture.width, picture.height),
    }
}

fn write_shape(ctx: &mut Ctx, out: &mut String, drawing: &Drawing) {
    match drawing {
        Drawing::Line { x1, y1, x2, y2, stroke } => {
            let flip_h = if x2 < x1 { r#" flipH="1""# } else { "" };
            let flip_v = if y2 < y1 { r#" flipV="1""# } else { "" };
            let (_, _, w, h) = bounds(drawing);
            let _ = write!(
                out,
                concat!(
                    r#"<wps:wsp><wps:cNvCnPr/><wps:spPr><a:xfrm{}{}><a:off x="0" y="0"/>"#,
                    r#"<a:ext cx="{}" cy="{}"/></a:xfrm><a:prstGeom prst="line"><a:avLst/></a:prstGeom>"#,
                ),
                flip_h,
                flip_v,
                emu(w),
                emu(h)
            );
            write_line_props(out, Some(*stroke));
            out.push_str("</wps:spPr><wps:bodyPr/></wps:wsp>");
        }
        Drawing::Rect { width, height, fill, stroke, .. } => {
            let _ = write!(
                out,
                concat!(
                    r#"<wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x="0" y="0"/>"#,
                    r#"<a:ext cx="{}" cy="{}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom>"#,
                ),
                emu(*width),
                emu(*height)
            );
            write_fill(out, *fill);
            write_line_props(out, *stroke);
            out.push_str("</wps:spPr><wps:bodyPr/></wps:wsp>");
        }
        Drawing::TextBox { width, height, line_exact, inlines, .. } => {
            write_text_box(ctx, out, *width, *height, *line_exact, inlines);
        }
        Drawing::Picture { .. } => unreachable!("pictures are written as pic:pic"),
    }
}

fn write_text_box(
    ctx: &mut Ctx,
    out: &mut String,
    width: f64,
    height: f64,
    line_exact: f64,
    inlines: &[Inline],
) {
    let _ = write!(
        out,
        concat!(
            r#"<wps:wsp><wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/>"#,
            r#"<a:ext cx="{}" cy="{}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom>"#,
            r#"<a:noFill/><a:ln><a:noFill/></a:ln></wps:spPr><wps:txbx><w:txbxContent>"#,
            r#"<w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="{}" w:lineRule="exact"/>"#,
            r#"<w:ind w:left="0" w:right="0" w:firstLine="0"/><w:jc w:val="left"/></w:pPr>"#,
        ),
        emu(width),
        emu(height),
        twips(line_exact).max(1),
    );
    // The text box paragraph names no style, so its runs are measured against Normal.
    let normal = ctx.styles.normal.run.clone();
    ctx.with_run_base(normal, |ctx| {
        for inline in inlines {
            write_inline(ctx, out, inline);
        }
    });
    out.push_str(concat!(
        r#"</w:p></w:txbxContent></wps:txbx>"#,
        r#"<wps:bodyPr rot="0" wrap="none" lIns="0" tIns="0" rIns="0" bIns="0" anchor="t" anchorCtr="0" upright="1">"#,
        r#"<a:noAutofit/></wps:bodyPr></wps:wsp>"#,
    ));
}

fn write_fill(out: &mut String, fill: Option<Rgb>) {
    match fill {
        Some(color) => {
            let _ = write!(out, r#"<a:solidFill><a:srgbClr val="{}"/></a:solidFill>"#, color.hex());
        }
        None => out.push_str("<a:noFill/>"),
    }
}

fn write_line_props(out: &mut String, stroke: Option<Border>) {
    match stroke {
        Some(stroke) => {
            let _ = write!(
                out,
                r#"<a:ln w="{}"><a:solidFill><a:srgbClr val="{}"/></a:solidFill></a:ln>"#,
                emu(stroke.width),
                stroke.color.hex()
            );
        }
        None => out.push_str("<a:ln><a:noFill/></a:ln>"),
    }
}

/// Writes an inline (in-line-with-text) picture.
pub fn write_inline_picture(ctx: &mut Ctx, out: &mut String, picture: &Picture) {
    let id = ctx.next_id();
    let _ = write!(
        out,
        concat!(
            r#"<w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0">"#,
            r#"<wp:extent cx="{w}" cy="{h}"/><wp:effectExtent l="0" t="0" r="0" b="0"/>"#,
            r#"<wp:docPr id="{id}" name="Picture {id}"/>"#,
            r#"<wp:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect="1"/></wp:cNvGraphicFramePr>"#,
        ),
        w = emu(picture.width),
        h = emu(picture.height),
        id = id,
    );
    write_pic_graphic(out, picture, id);
    out.push_str("</wp:inline></w:drawing>");
}

fn write_pic_graphic(out: &mut String, picture: &Picture, id: u32) {
    let _ = write!(
        out,
        concat!(
            r#"<a:graphic><a:graphicData uri="{uri}"><pic:pic>"#,
            r#"<pic:nvPicPr><pic:cNvPr id="{id}" name="image{id}"/><pic:cNvPicPr/></pic:nvPicPr>"#,
            r#"<pic:blipFill><a:blip r:embed="{rel}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>"#,
            r#"<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{w}" cy="{h}"/></a:xfrm>"#,
            r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic>"#,
        ),
        uri = PIC_URI,
        id = id,
        rel = super::media_rel_id(picture.media),
        w = emu(picture.width),
        h = emu(picture.height),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchors_lines_to_page() {
        let mut ctx = Ctx::default();
        let mut out = String::new();
        let line = Drawing::Line {
            x1: 84.0,
            y1: 0.0,
            x2: 84.0,
            y2: 792.0,
            stroke: Border { width: 0.5, color: Rgb::BLACK },
        };
        write_anchor(&mut ctx, &mut out, &line, true);
        assert!(out.contains(r#"relativeFrom="page"><wp:posOffset>1066800<"#));
        assert!(out.contains(r#"<wp:extent cx="0" cy="10058400"/>"#));
        assert!(out.contains(r#"prst="line""#));
        assert!(out.contains(r#"behindDoc="1""#));
    }

    #[test]
    fn text_boxes_do_not_wrap_and_have_no_insets() {
        let mut ctx = Ctx::default();
        let mut out = String::new();
        let tb = Drawing::TextBox {
            x: 10.0,
            y: 20.0,
            width: 30.0,
            height: 24.0,
            line_exact: 24.0,
            inlines: vec![Inline::Text { text: "1".into(), props: Default::default() }],
        };
        write_anchor(&mut ctx, &mut out, &tb, true);
        assert!(out.contains(r#"wrap="none" lIns="0" tIns="0" rIns="0" bIns="0""#));
        assert!(out.contains(r#"w:line="480" w:lineRule="exact""#));
        assert!(out.contains(">1</w:t>"));
    }

    #[test]
    fn ids_are_unique() {
        let mut ctx = Ctx::default();
        let mut out = String::new();
        let rect = Drawing::Rect { x: 0.0, y: 0.0, width: 1.0, height: 1.0, fill: None, stroke: None };
        write_anchor(&mut ctx, &mut out, &rect, true);
        write_anchor(&mut ctx, &mut out, &rect, true);
        assert!(out.contains(r#"docPr id="1""#));
        assert!(out.contains(r#"docPr id="2""#));
    }
}
