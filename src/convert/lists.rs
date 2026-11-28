//! Bullet and numbered lists.
//!
//! Each item becomes indented paragraphs; the first paragraph carries the
//! marker followed by a tab, with a hanging indent so wrapped lines align
//! with the item body, mirroring Typst's marker / body columns.

use typst::diag::SourceResult;
use comemo::Track;
use typst::foundations::{Content, Context, Depth, Packed, Resolve, Smart, StyleChain};
use typst::introspection::SplitLocator;
use typst::layout::Length;
use typst::model::{EnumElem, ListElem, Numbering, ParElem, ParbreakElem};
use typst::pdf::PdfMarkerTag;
use typst::text::TextElem;

use super::{Converter, linked};
use super::flow::{self, Elem, FlowItem};
use super::text::{run_props, text_width};
use crate::model::{Block, Inline};

/// Geometry shared by list and enum items.
struct ItemLayout {
    indent: f64,
    body_indent: f64,
    gap: f64,
}

impl Converter<'_, '_> {
    pub fn list(
        &mut self,
        locator: &mut SplitLocator,
        list: &Packed<ListElem>,
        styles: StyleChain,
        width: f64,
    ) -> SourceResult<Elem> {
        let depth = styles.get(ListElem::depth).0;
        let marker = list
            .marker
            .get_ref(styles)
            .resolve(self.engine, styles, depth)?
            .aligned(list.marker_align.get(styles));
        let layout = item_layout(
            list.indent.get(styles),
            list.body_indent.get(styles),
            list.spacing.get(styles),
            list.tight.get(styles),
            styles,
        );
        let wide = !list.tight.get(styles);
        // Like Typst: nested lists see one more level of depth (so their
        // markers change), and wide lists turn item text into paragraphs.
        let items: Vec<Item> = list
            .children
            .iter()
            .map(|item| Item::new(marker.clone(), item_body(&item.body, wide).set(ListElem::depth, Depth(1))))
            .collect();
        self.items(locator, items, &layout, styles, width)
    }

    pub fn enumeration(
        &mut self,
        locator: &mut SplitLocator,
        list: &Packed<EnumElem>,
        styles: StyleChain,
        width: f64,
    ) -> SourceResult<Elem> {
        let numbering = list.numbering.get_ref(styles).clone();
        let reversed = list.reversed.get(styles);
        let count = list.children.len() as u64;
        let mut number = match list.start.get(styles) {
            Smart::Custom(start) => start,
            Smart::Auto if reversed => count,
            Smart::Auto => 1,
        };
        let layout = item_layout(
            list.indent.get(styles),
            list.body_indent.get(styles),
            list.spacing.get(styles),
            list.tight.get(styles),
            styles,
        );
        let wide = !list.tight.get(styles);
        let full = list.full.get(styles);
        let mut parents = styles.get_cloned(EnumElem::parents);
        let mut items = Vec::new();
        for item in &list.children {
            if let Smart::Custom(n) = item.number.get(styles) {
                number = n;
            }
            // Mirrors typst-layout's enum numbering, including nesting.
            let context = Context::new(None, Some(styles));
            let label = if full {
                parents.push(number);
                let shown = numbering.apply(self.engine, context.track(), item.span(), &parents)?.display();
                parents.pop();
                shown
            } else {
                match &numbering {
                    Numbering::Pattern(pattern) => TextElem::packed(pattern.apply_kth(
                        self.engine,
                        item.span(),
                        parents.len(),
                        number,
                    )),
                    other => other.apply(self.engine, context.track(), item.span(), &[number])?.display(),
                }
            };
            let label = label.aligned(list.number_align.get(styles)).set(TextElem::overhang, false);
            let body = item_body(&item.body, wide).set(EnumElem::parents, smallvec::smallvec![number]);
            items.push(Item::new(label, body));
            number = if reversed { number.saturating_sub(1) } else { number.saturating_add(1) };
        }
        self.items(locator, items, &layout, styles, width)
    }

    fn items(
        &mut self,
        locator: &mut SplitLocator,
        items: Vec<Item>,
        layout: &ItemLayout,
        styles: StyleChain,
        width: f64,
    ) -> SourceResult<Elem> {
        let world = self.engine.world;
        let marker_width = items
            .iter()
            .map(|item| text_width(world, styles, &item.label))
            .fold(0.0, f64::max);
        let hanging = marker_width + layout.body_indent;
        let left = layout.indent + hanging;
        let body_width = width - left;

        // Like Typst's list layouter, draw marker and body locators for all
        // items up front.
        let locators: Vec<_> = items
            .iter()
            .map(|item| {
                let _marker = locator.next(&item.marker.span());
                locator.next(&item.body.span())
            })
            .collect();

        let mut flow_items = Vec::new();
        for (i, (item, body_locator)) in items.into_iter().zip(locators).enumerate() {
            if i > 0 {
                flow_items.push(FlowItem::Space { amount: layout.gap, weakness: 0 });
            }
            let label = item.label;
            let mut elem = linked(body_locator, |locator| {
                self.content_flow(locator, &item.body, styles, body_width)
            })?;
            indent_blocks(&mut elem.blocks, left);
            match elem.blocks.first_mut() {
                Some(Block::Paragraph(par)) => {
                    par.props.indent_first = -hanging;
                    let props = run_props(styles);
                    par.inlines.insert(0, Inline::Tab { props: props.clone() });
                    par.inlines.insert(0, Inline::Text { text: label, props });
                }
                _ => {
                    let marker = Block::Paragraph(crate::model::Paragraph {
                        props: crate::model::ParProps {
                            indent_left: layout.indent,
                            ..Default::default()
                        },
                        inlines: vec![Inline::Text { text: label, props: run_props(styles) }],
                    });
                    elem.blocks.insert(0, marker);
                }
            }
            flow_items.push(FlowItem::Elem(elem));
        }
        let resolved = flow::resolve(flow_items);
        Ok(Elem { blocks: resolved.blocks, top: resolved.top, bottom: resolved.bottom })
    }
}

fn item_layout(
    indent: Length,
    body_indent: Length,
    spacing: Smart<Length>,
    tight: bool,
    styles: StyleChain,
) -> ItemLayout {
    let gap = match spacing {
        Smart::Custom(length) => length,
        Smart::Auto if tight => styles.get(ParElem::leading),
        Smart::Auto => styles.get(ParElem::spacing),
    };
    ItemLayout {
        indent: indent.resolve(styles).to_pt(),
        body_indent: body_indent.resolve(styles).to_pt(),
        gap: gap.resolve(styles).to_pt(),
    }
}

/// A list item as Typst's list layouter sees it: marker and body wrapped in
/// PDF marker tags (their spans key the item's locators).
struct Item {
    label: String,
    marker: Content,
    body: Content,
}

impl Item {
    fn new(marker: Content, body: Content) -> Self {
        Self {
            label: marker.plain_text().to_string(),
            marker: PdfMarkerTag::ListItemLabel(marker),
            body: PdfMarkerTag::ListItemBody(body),
        }
    }
}

/// Typst turns the text of wide (non-tight) list items into paragraphs.
fn item_body(body: &Content, wide: bool) -> Content {
    if wide { body.clone() + ParbreakElem::shared().clone() } else { body.clone() }
}

/// Indents all paragraphs (including those nested in tables) by `left`.
fn indent_blocks(blocks: &mut [Block], left: f64) {
    for block in blocks {
        match block {
            Block::Paragraph(par) => par.props.indent_left += left,
            Block::Table(_) => {}
        }
    }
}
