//! Absolutely placed content (`place`) in the body.
//!
//! Word has no counterpart of Typst's placement inside a container, so placed
//! content is taken from the finished paged layout instead: Typst brackets
//! every placed element's items with its start and end tags, which gives each
//! element's exact position on its page. The converter then anchors these
//! drawings to a paragraph at the element's place in the flow, so they land
//! on the same page.

use std::collections::HashMap;

use typst::introspection::{Location, Tag};
use typst::layout::{Frame, FrameItem, PlaceElem, Size, Transform};
use typst::pdf::ArtifactElem;
use typst_layout::PagedDocument;

use super::Converter;
use super::furniture::{keep_leftover, native_drawing};
use crate::model::Drawing;

/// Drawings of every placed element in the body, by element location.
pub type PlacedIndex = HashMap<Location, Vec<Drawing>>;

/// Collects the drawings of all placed elements outside page furniture.
pub fn index(conv: &mut Converter, paged: &PagedDocument) -> PlacedIndex {
    let mut out = PlacedIndex::new();
    for page in paged.pages() {
        let mut walk = Walk { page_size: page.frame.size(), ..Walk::default() };
        walk_frame(&mut walk, &page.frame, Transform::identity());
        for (loc, leftover) in walk.leftovers {
            conv.warn(
                typst::syntax::Span::detached(),
                "placed content without a Word equivalent was embedded as an image",
            );
            let picture = conv.embed_frame(leftover);
            walk.drawings.entry(loc).or_default().insert(0, Drawing::Picture { x: 0.0, y: 0.0, picture });
        }
        out.extend(walk.drawings);
    }
    out
}

#[derive(Default)]
struct Walk {
    page_size: Size,
    /// Open placed elements (outermost first) and open artifacts.
    places: Vec<Location>,
    artifacts: Vec<Location>,
    drawings: PlacedIndex,
    leftovers: Vec<(Location, Frame)>,
}

fn walk_frame(walk: &mut Walk, frame: &Frame, ts: Transform) {
    for (pos, item) in frame.items() {
        match item {
            FrameItem::Tag(Tag::Start(elem, _)) => {
                let Some(loc) = elem.location() else { continue };
                if elem.is::<ArtifactElem>() {
                    walk.artifacts.push(loc);
                } else if elem.is::<PlaceElem>() && walk.artifacts.is_empty() {
                    walk.places.push(loc);
                    walk.drawings.entry(loc).or_default();
                }
            }
            FrameItem::Tag(Tag::End(loc, ..)) => {
                if walk.artifacts.last() == Some(loc) {
                    walk.artifacts.pop();
                } else if walk.places.last() == Some(loc) {
                    walk.places.pop();
                }
            }
            FrameItem::Group(group) => {
                let inner = ts.pre_concat(Transform::translate(pos.x, pos.y)).pre_concat(group.transform);
                walk_frame(walk, &group.frame, inner);
            }
            _ => {
                // Nested placements belong to the outermost one, whose body
                // the converter never visits.
                let Some(&owner) = walk.places.first() else { continue };
                match native_drawing(*pos, item, ts, None) {
                    Some(Some((drawing, _))) => walk.drawings.entry(owner).or_default().push(drawing),
                    Some(None) => {}
                    None => {
                        let index = match walk.leftovers.iter().position(|(l, _)| *l == owner) {
                            Some(index) => index,
                            None => {
                                walk.leftovers.push((owner, Frame::soft(walk.page_size)));
                                walk.leftovers.len() - 1
                            }
                        };
                        keep_leftover(&mut walk.leftovers[index].1, *pos, item, ts);
                    }
                }
            }
        }
    }
}
