//! Top-level page runs.
//!
//! Typst splits the document's top-level children into page runs at page
//! breaks and gives each run its own locator, then a flow locator inside it.
//! Element locations (and so `context`, counters and queries in nested
//! content) depend on that chain, so this mirrors `typst-layout`'s
//! `pages::collect` and `layout_page_run` exactly.

use rustc_hash::FxHashSet;
use typst::diag::SourceResult;
use typst::introspection::{SplitLocator, Tag, TagElem};
use typst::layout::PagebreakElem;
use typst::routines::Pair;

use super::{Converter, linked};
use super::block::FlowState;
use super::flow::FlowItem;

impl Converter<'_, '_> {
    /// Converts the document's top-level children.
    pub fn top_level_flow<'a>(
        &mut self,
        locator: &mut SplitLocator<'a>,
        mut children: &mut [Pair<'a>],
        width: f64,
    ) -> SourceResult<Vec<FlowItem>> {
        let mut state = FlowState::default();
        let mut items = Vec::new();
        let mut staged_empty_page = true;

        while let Some(&(elem, styles)) = children.first() {
            // Typst keys the run's locator by the element first in line,
            // before tags are migrated.
            let first = elem;
            if let Some(pagebreak) = elem.to_packed::<PagebreakElem>() {
                let strong = !pagebreak.weak.get(styles);
                if strong && staged_empty_page {
                    let _ = locator.next(&elem.span());
                }
                if pagebreak.to.get(styles).is_some() {
                    let _ = locator.next(&elem.span());
                }
                staged_empty_page |= strong;
                // Feed the break through the normal flow (spacing, flags).
                let mut scratch = typst::introspection::Locator::root().split();
                self.flow_into(&mut scratch, &children[..1], width, &mut state, &mut items)?;
                children = &mut children[1..];
                continue;
            }

            let end = children.iter().take_while(|(c, _)| !c.is::<PagebreakElem>()).count();
            let end = migrate_unterminated_tags(children, end);
            if end == 0 {
                continue;
            }
            let (group, rest) = children.split_at_mut(end);
            children = rest;
            if group.iter().all(|(c, _)| c.is::<TagElem>()) {
                continue;
            }

            let run = locator.next(&first.span());
            linked(run, |run| {
                let mut flow = run.next(&()).split();
                self.flow_into(&mut flow, group, width, &mut state, &mut items)
            })?;
            staged_empty_page = false;
        }
        Ok(items)
    }
}

/// Copy of `typst-layout`'s tag migration at page-run boundaries.
fn migrate_unterminated_tags(children: &mut [Pair], mid: usize) -> usize {
    let (before, after) = children.split_at(mid);
    let start = mid - before.iter().rev().take_while(|&(c, _)| c.is::<TagElem>()).count();
    let end = mid + after.iter().take_while(|&(c, _)| c.is::<PagebreakElem>()).count();

    let excluded: FxHashSet<_> = children[start..mid]
        .iter()
        .filter_map(|(c, _)| match c.to_packed::<TagElem>()?.tag {
            Tag::Start(..) => None,
            Tag::End(loc, ..) => Some(loc),
        })
        .collect();

    let key = |(c, _): &Pair| match c.to_packed::<TagElem>() {
        Some(elem) => {
            if excluded.contains(&elem.tag.location()) {
                -1
            } else {
                1
            }
        }
        None => 0,
    };

    children[start..end].sort_by_key(key);
    start + children[start..end].iter().take_while(|pair| key(pair) == -1).count()
}
