//! Page furniture: the background, header and footer of each page, taken from
//! Typst's finished layout and reproduced as page-anchored drawings.
//!
//! Typst marks marginals as PDF artifacts, so their items are bracketed by
//! artifact tags in the page frame. Text becomes non-wrapping text boxes
//! (editable), straight lines and rectangles become shapes, and anything else
//! is rendered into a transparent full-page picture. Text that changes with
//! the page number between page 1 and 2 becomes a Word `PAGE` field.

use typst::introspection::{Location, Tag};
use typst::foundations::StyleChain;
use typst::layout::{Frame, FrameItem, GroupItem, Point, Transform};
use typst::pdf::{ArtifactElem, ArtifactKind};
use typst::visualize::Geometry;
use typst_layout::{Page, PagedDocument};

use super::Converter;
use super::block::border;
use super::flow::BASELINE_RATIO;
use super::text::{frame_run_props, paint_rgb};
use crate::model::{Drawing, Inline};

/// Extra width given to text boxes, absorbing font-metric differences.
const TEXT_BOX_SLACK: f64 = 2.0;

/// Line height of text boxes without a given pitch, relative to font size.
const TEXT_BOX_LINE: f64 = 1.2;

/// Furniture for the Word section.
pub struct Furniture {
    pub default: Vec<Drawing>,
    pub first: Option<Vec<Drawing>>,
}

/// A furniture drawing plus where it came from.
#[derive(Debug, Clone)]
struct Piece {
    drawing: Drawing,
    kind: ArtifactKind,
    text: Option<String>,
}

/// Extracts furniture from the first pages of the paged layout.
pub fn extract(conv: &mut Converter, paged: &PagedDocument, pitch: f64) -> Furniture {
    let pages = paged.pages();
    let Some(first) = pages.first() else {
        return Furniture { default: vec![], first: None };
    };
    let mut first_pieces = page_pieces(conv, first, pitch);
    let Some(second) = pages.get(1) else {
        mark_single_page_numbers(&mut first_pieces, first.number);
        return Furniture { default: drawings(first_pieces), first: None };
    };
    let mut second_pieces = page_pieces(conv, second, pitch);
    mark_page_numbers(&mut first_pieces, &mut second_pieces, first.number, second.number);

    let first_drawings = drawings(first_pieces);
    let second_drawings = drawings(second_pieces);
    if format!("{first_drawings:?}") == format!("{second_drawings:?}") {
        Furniture { default: first_drawings, first: None }
    } else {
        Furniture { default: second_drawings, first: Some(first_drawings) }
    }
}

fn drawings(pieces: Vec<Piece>) -> Vec<Drawing> {
    pieces.into_iter().map(|piece| piece.drawing).collect()
}

/// State while walking a page frame.
struct Walk {
    /// Open marginal artifacts.
    stack: Vec<(Location, ArtifactKind)>,
    pieces: Vec<Piece>,
    /// Items without a native Word representation.
    leftover: Frame,
    pitch: f64,
}

fn page_pieces(conv: &mut Converter, page: &Page, pitch: f64) -> Vec<Piece> {
    let mut walk = Walk {
        stack: Vec::new(),
        pieces: Vec::new(),
        leftover: Frame::soft(page.frame.size()),
        pitch,
    };
    walk_frame(&mut walk, &page.frame, Transform::identity());
    let mut pieces = walk.pieces;
    if walk.leftover.items().next().is_some() {
        conv.warn(
            typst::syntax::Span::detached(),
            "some page decorations (curves, images, gradients) were embedded as an image",
        );
        let picture = conv.embed_frame(walk.leftover);
        pieces.insert(
            0,
            Piece { drawing: Drawing::Picture { x: 0.0, y: 0.0, picture }, kind: ArtifactKind::Background, text: None },
        );
    }
    pieces
}

fn walk_frame(walk: &mut Walk, frame: &Frame, ts: Transform) {
    for (pos, item) in frame.items() {
        match item {
            FrameItem::Tag(Tag::Start(elem, _)) => {
                if let Some(artifact) = elem.to_packed::<ArtifactElem>()
                    && let Some(loc) = elem.location()
                {
                    walk.stack.push((loc, artifact.kind.get(StyleChain::default())));
                }
            }
            FrameItem::Tag(Tag::End(loc, ..)) => {
                if walk.stack.last().is_some_and(|(open, _)| open == loc) {
                    walk.stack.pop();
                }
            }
            FrameItem::Group(group) => {
                let inner = ts
                    .pre_concat(Transform::translate(pos.x, pos.y))
                    .pre_concat(group.transform);
                walk_frame(walk, &group.frame, inner);
            }
            _ => {
                if let Some(&(_, kind)) = walk.stack.last() {
                    collect_item(walk, kind, *pos, item, ts);
                }
            }
        }
    }
}

fn is_translation(ts: Transform) -> bool {
    ts.sx.get() == 1.0 && ts.sy.get() == 1.0 && ts.kx.get() == 0.0 && ts.ky.get() == 0.0
}

fn collect_item(walk: &mut Walk, kind: ArtifactKind, pos: Point, item: &FrameItem, ts: Transform) {
    match native_drawing(pos, item, ts, Some(walk.pitch)) {
        Some(Some((drawing, text))) => walk.pieces.push(Piece { drawing, kind, text }),
        Some(None) => {}
        None => keep_leftover(&mut walk.leftover, pos, item, ts),
    }
}

/// Converts a frame item at `pos` under transform `ts` into a page-anchored
/// drawing (with its text, if any). Returns `Some(None)` for items that need
/// no drawing and `None` for items without a native Word representation.
/// Text boxes use exact lines `pitch` tall, or a height derived from the font
/// size when `pitch` is `None`.
pub(super) fn native_drawing(
    pos: Point,
    item: &FrameItem,
    ts: Transform,
    pitch: Option<f64>,
) -> Option<Option<(Drawing, Option<String>)>> {
    if !is_translation(ts) {
        return None;
    }
    let at = pos.transform(ts);
    match item {
        FrameItem::Text(text) => {
            let props = frame_run_props(&text.font, text.size, &text.fill);
            let pitch = pitch.unwrap_or(text.size.to_pt() * TEXT_BOX_LINE);
            let drawing = Drawing::TextBox {
                x: at.x.to_pt(),
                y: at.y.to_pt() - BASELINE_RATIO * pitch,
                width: text.width().to_pt() + TEXT_BOX_SLACK,
                height: pitch,
                line_exact: pitch,
                inlines: vec![Inline::Text { text: text.text.to_string(), props }],
            };
            Some(Some((drawing, Some(text.text.to_string()))))
        }
        FrameItem::Shape(shape, _) => match &shape.geometry {
            Geometry::Line(delta) if shape.stroke.is_some() => {
                let end = at + *delta;
                let drawing = Drawing::Line {
                    x1: at.x.to_pt(),
                    y1: at.y.to_pt(),
                    x2: end.x.to_pt(),
                    y2: end.y.to_pt(),
                    stroke: border(shape.stroke.as_ref().unwrap()),
                };
                Some(Some((drawing, None)))
            }
            Geometry::Rect(size) => {
                let fill = shape.fill.as_ref().map(paint_rgb);
                if fill.is_some_and(|f| f.is_none()) {
                    return None; // gradient or tiling fill
                }
                let drawing = Drawing::Rect {
                    x: at.x.to_pt(),
                    y: at.y.to_pt(),
                    width: size.x.to_pt(),
                    height: size.y.to_pt(),
                    fill: fill.flatten(),
                    stroke: shape.stroke.as_ref().map(border),
                };
                Some(Some((drawing, None)))
            }
            _ => None,
        },
        FrameItem::Link(..) => Some(None),
        _ => None,
    }
}

/// Keeps an item without a native representation at its place in
/// `leftover`: wrapped in a group carrying the accumulated transform.
pub(super) fn keep_leftover(leftover: &mut Frame, pos: Point, item: &FrameItem, ts: Transform) {
    let mut single = Frame::soft(leftover.size());
    single.push(pos, item.clone());
    let mut group = GroupItem::new(single);
    group.transform = ts;
    leftover.push(Point::zero(), FrameItem::Group(group));
}

/// Replaces page numbers in header/footer text with `PAGE` fields where the
/// text of page 1 and page 2 differs only by the page number.
fn mark_page_numbers(first: &mut [Piece], second: &mut [Piece], n1: u64, n2: u64) {
    if first.len() != second.len() {
        return;
    }
    for (a, b) in first.iter_mut().zip(second.iter_mut()) {
        let (Some(ta), Some(tb)) = (a.text.clone(), b.text.clone()) else { continue };
        if ta == tb {
            continue;
        }
        for format in PageFormat::ALL {
            let (s1, s2) = (format.apply(n1), format.apply(n2));
            if ta.contains(&s1)
                && tb.contains(&s2)
                && ta.replacen(&s1, "\u{0}", 1) == tb.replacen(&s2, "\u{0}", 1)
            {
                to_page_field(a, &ta, &s1, format);
                to_page_field(b, &tb, &s2, format);
                break;
            }
        }
    }
}

/// Page number styles that map onto Word `PAGE` field switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PageFormat {
    Arabic,
    LowerRoman,
    UpperRoman,
    LowerAlpha,
    UpperAlpha,
}

impl PageFormat {
    const ALL: [Self; 5] =
        [Self::Arabic, Self::LowerRoman, Self::UpperRoman, Self::LowerAlpha, Self::UpperAlpha];

    fn apply(self, n: u64) -> String {
        match self {
            Self::Arabic => n.to_string(),
            Self::LowerRoman => roman(n).to_lowercase(),
            Self::UpperRoman => roman(n),
            Self::LowerAlpha => alpha(n).to_lowercase(),
            Self::UpperAlpha => alpha(n),
        }
    }

    fn instr(self) -> &'static str {
        match self {
            Self::Arabic => "PAGE",
            Self::LowerRoman => "PAGE \\* roman",
            Self::UpperRoman => "PAGE \\* ROMAN",
            Self::LowerAlpha => "PAGE \\* alphabetic",
            Self::UpperAlpha => "PAGE \\* ALPHABETIC",
        }
    }
}

fn roman(mut n: u64) -> String {
    const TABLE: [(u64, &str); 13] = [
        (1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"), (90, "XC"),
        (50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I"),
    ];
    let mut out = String::new();
    for (value, numeral) in TABLE {
        while n >= value {
            out.push_str(numeral);
            n -= value;
        }
    }
    out
}

/// Spreadsheet-style letters: A..Z, AA, AB, ...
fn alpha(mut n: u64) -> String {
    let mut out = Vec::new();
    while n > 0 {
        n -= 1;
        out.push((b'A' + (n % 26) as u8) as char);
        n /= 26;
    }
    out.iter().rev().collect()
}

/// On a one-page document, header/footer text equal to the page number is
/// taken to be the page number.
fn mark_single_page_numbers(pieces: &mut [Piece], number: u64) {
    let s = number.to_string();
    for piece in pieces.iter_mut() {
        if matches!(piece.kind, ArtifactKind::Header | ArtifactKind::Footer)
            && piece.text.as_deref().map(str::trim) == Some(s.as_str())
        {
            let text = piece.text.clone().unwrap();
            to_page_field(piece, &text, &s, PageFormat::Arabic);
        }
    }
}

fn to_page_field(piece: &mut Piece, text: &str, number: &str, format: PageFormat) {
    let Drawing::TextBox { inlines, .. } = &mut piece.drawing else { return };
    let Some(Inline::Text { props, .. }) = inlines.first().cloned() else { return };
    let Some(index) = text.find(number) else { return };
    let (before, after) = (&text[..index], &text[index + number.len()..]);
    let mut out = Vec::new();
    if !before.is_empty() {
        out.push(Inline::Text { text: before.into(), props: props.clone() });
    }
    out.push(Inline::Field { instr: format.instr().into(), shown: number.into(), props: props.clone() });
    if !after.is_empty() {
        out.push(Inline::Text { text: after.into(), props });
    }
    *inlines = out;
    piece.text = Some(format!("{before}{{PAGE}}{after}"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::RunProps;

    fn text_piece(text: &str, kind: ArtifactKind) -> Piece {
        Piece {
            drawing: Drawing::TextBox {
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 24.0,
                line_exact: 24.0,
                inlines: vec![Inline::Text { text: text.into(), props: RunProps::default() }],
            },
            kind,
            text: Some(text.into()),
        }
    }

    #[test]
    fn differing_page_numbers_become_fields() {
        let mut a = vec![text_piece("Page 1 of 3", ArtifactKind::Footer), text_piece("1", ArtifactKind::Background)];
        let mut b = vec![text_piece("Page 2 of 3", ArtifactKind::Footer), text_piece("1", ArtifactKind::Background)];
        mark_page_numbers(&mut a, &mut b, 1, 2);
        assert_eq!(a[0].text.as_deref(), Some("Page {PAGE} of 3"));
        assert_eq!(b[0].text.as_deref(), Some("Page {PAGE} of 3"));
        // Line numbers in the background are identical on both pages.
        assert_eq!(a[1].text.as_deref(), Some("1"));
    }

    #[test]
    fn single_page_only_marks_header_and_footer() {
        let mut pieces = vec![text_piece("1", ArtifactKind::Background), text_piece("1", ArtifactKind::Footer)];
        mark_single_page_numbers(&mut pieces, 1);
        assert_eq!(pieces[0].text.as_deref(), Some("1"));
        assert_eq!(pieces[1].text.as_deref(), Some("{PAGE}"));
    }
}
