//! A variant of the standard library used when realizing content for DOCX.
//!
//! The paged target turns grids, tables, lists, lines and padding into opaque layout
//! callbacks. For DOCX we need their structure, so those native show rules
//! are replaced with rules that wrap the untouched element in a plain block.
//! Everything else (user show rules, set rules, paragraph grouping, the
//! inline rules for `strong`, `emph`, ...) behaves exactly as for PDF.

use typst::foundations::{Content, NativeElement, NativeRuleMap, Packed, Target};
use typst::foundations::Smart;
use typst::layout::{Alignment, BlockBody, BlockElem, GridCell, GridElem, PadElem, VElem};
use typst::model::{EnumElem, ListElem, ParElem, TableCell, TableElem};
use typst::visualize::LineElem;
use typst::Library;

/// Builds the DOCX realization library from the standard one.
pub fn docx_library(base: &Library) -> Library {
    let mut lib = base.clone();
    let mut rules = NativeRuleMap::new();
    typst_layout::register(&mut rules);
    rules.replace::<GridElem>(Target::Paged, |elem, _, _| Ok(wrap(elem)));
    rules.replace::<TableElem>(Target::Paged, |elem, _, _| Ok(wrap(elem)));
    rules.replace::<LineElem>(Target::Paged, |elem, _, _| Ok(wrap(elem)));
    // Padding becomes paragraph indents and spacing.
    rules.replace::<PadElem>(Target::Paged, |elem, _, _| Ok(wrap(elem)));
    // Cells: keep the alignment but not the padding, which becomes Word cell
    // margins (Typst pads with an opaque layout block).
    rules.replace::<GridCell>(Target::Paged, |elem, _, styles| {
        Ok(aligned(elem.body.clone(), elem.align.get(styles)))
    });
    rules.replace::<TableCell>(Target::Paged, |elem, _, styles| {
        Ok(aligned(elem.body.clone(), elem.align.get(styles)))
    });
    rules.replace::<ListElem>(Target::Paged, |elem, _, styles| {
        let tight = elem.tight.get(styles);
        let spacing = elem.spacing.get(styles);
        Ok(with_tight_spacing(wrap(elem), tight, spacing, styles))
    });
    rules.replace::<EnumElem>(Target::Paged, |elem, _, styles| {
        let tight = elem.tight.get(styles);
        let spacing = elem.spacing.get(styles);
        Ok(with_tight_spacing(wrap(elem), tight, spacing, styles))
    });
    lib.rules = rules;
    lib
}

fn aligned(body: Content, align: Smart<Alignment>) -> Content {
    match align {
        Smart::Custom(align) => body.aligned(align),
        Smart::Auto => body,
    }
}

/// Wraps an element in a default block so that it is treated as block-level
/// content while keeping the element itself intact.
fn wrap<T: NativeElement>(elem: &Packed<T>) -> Content {
    BlockElem::new()
        .with_body(Some(BlockBody::Content(elem.clone().pack())))
        .pack()
        .spanned(elem.span())
}

/// Mirrors the paged rule: tight lists pull up with weak attached spacing.
fn with_tight_spacing(
    realized: Content,
    tight: bool,
    spacing: typst::foundations::Smart<typst::layout::Length>,
    styles: typst::foundations::StyleChain,
) -> Content {
    if !tight {
        return realized;
    }
    let spacing = spacing.unwrap_or_else(|| styles.get(ParElem::leading));
    VElem::new(spacing.into()).with_weak(true).with_attach(true).pack() + realized
}

/// Returns the wrapped element if `body` is the body of a wrapper block.
///
/// Wrappers hold elements that already went through realization (they are
/// prepared, and grids/tables carry their resolved cell grid). A block the
/// user wrote around a grid holds an unrealized one and is a real block.
pub fn unwrap_marker(body: &Content) -> Option<&Content> {
    let is_marker = body.is_prepared()
        && (body.is::<GridElem>()
            || body.is::<TableElem>()
            || body.is::<LineElem>()
            || body.is::<PadElem>()
            || body.is::<ListElem>()
            || body.is::<EnumElem>());
    is_marker.then_some(body)
}
