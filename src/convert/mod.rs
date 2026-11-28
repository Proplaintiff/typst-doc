//! Conversion of realized Typst content into the DOCX model.
//!
//! Body content is converted structurally (paragraphs, tables) so the Word
//! file stays editable. Page furniture (background, header, footer) is taken
//! from the finished paged layout and reproduced as page-anchored drawings, so
//! any page decoration Typst can draw lands at exactly the same place.

mod block;
mod fallback;
mod fonts;
pub mod flow;
mod furniture;
mod grid;
mod inline;
mod lists;
mod page;
mod placed;
mod runs;
pub mod text;

use comemo::{Track, TrackedMut};
use typst::diag::{SourceResult, warning};
use typst::engine::{Engine, Route};
use typst::foundations::{Content, StyleChain};
use typst::introspection::{Location, Locator, LocatorLink, SplitLocator};
use typst::model::DocumentInfo;
use typst::routines::{Arenas, FragmentKind, Pair, RealizationKind};
use typst::syntax::Span;
use typst::utils::LazyHash;
use typst::{Library, World};
use typst_layout::PagedDocument;

use crate::library::docx_library;
use crate::model::{Block, Document, Inline, Media};

/// Shared state for one conversion.
pub struct Converter<'a, 'e> {
    pub engine: &'a mut Engine<'e>,
    /// The standard library, for laying out fallback content.
    pub paged_library: &'a LazyHash<Library>,
    pub media: Vec<Media>,
    /// Word-vs-Typst top offsets of every converted paragraph.
    pub par_tops: Vec<f64>,
    /// The latest real document location seen, used to anchor measurement.
    pub measure_base: Location,
    /// Drawings of placed elements, taken from the paged layout.
    pub placed: placed::PlacedIndex,
}

impl Converter<'_, '_> {
    /// Emits a conversion warning.
    pub fn warn(&mut self, span: Span, message: &str) {
        self.engine.sink.warn(warning!(span, "docx: {}", message));
    }

    /// Realizes nested content (the body of a block, cell, list item...).
    pub fn realize_fragment<'x>(
        &mut self,
        locator: &mut SplitLocator,
        arenas: &'x Arenas,
        content: &'x Content,
        styles: StyleChain<'x>,
    ) -> SourceResult<(Vec<Pair<'x>>, FragmentKind)> {
        let mut kind = FragmentKind::Block;
        let pairs = (self.engine.library.routines.realize)(
            RealizationKind::Fragment { kind: &mut kind },
            self.engine,
            locator,
            arenas,
            content,
            styles,
        )?;
        Ok((pairs, kind))
    }

    /// Realizes the body of a paragraph into inline-level pairs.
    pub fn realize_par<'x>(
        &mut self,
        locator: &mut SplitLocator,
        arenas: &'x Arenas,
        content: &'x Content,
        styles: StyleChain<'x>,
    ) -> SourceResult<Vec<Pair<'x>>> {
        (self.engine.library.routines.realize)(
            RealizationKind::Par,
            self.engine,
            locator,
            arenas,
            content,
            styles,
        )
    }
}

/// Runs `f` with a locator re-anchored through a link, as Typst does on
/// entering its memoized layout functions (`layout_fragment`, `layout_par`,
/// `layout_page_run`). Links change location hashes, so they must be
/// mirrored for locations to match the paged layout.
pub fn linked<R>(locator: Locator, f: impl FnOnce(&mut SplitLocator) -> R) -> R {
    let link = LocatorLink::new(locator.track());
    let mut split = Locator::link(&link).split();
    f(&mut split)
}

/// Runs `f` with a locator in Typst's measurement mode: every location in
/// the content is resolved by finding the matching element (same key) in
/// the paged layout at or after `base`. Nested content converted outside
/// Typst's own layout thus gets the real locations, so `context`, counters
/// and queries see the right page. (An unknown base searches from the start.)
pub fn measured<R>(base: Location, span: Span, f: impl FnOnce(&mut SplitLocator) -> R) -> R {
    let link = LocatorLink::measure(base, span);
    let mut split = Locator::link(&link).split();
    f(&mut split)
}

/// Converts a document's content into the DOCX model.
pub fn convert(
    engine: &mut Engine,
    content: &Content,
    styles: StyleChain,
    paged: &PagedDocument,
) -> SourceResult<Document> {
    let paged_library = engine.library;
    let library = LazyHash::new(docx_library(engine.library));
    let mut engine = Engine {
        library: &library,
        world: engine.world,
        introspector: engine.introspector,
        traced: engine.traced,
        sink: TrackedMut::reborrow_mut(&mut engine.sink),
        route: Route::extend(engine.route.track()),
    };

    // Mirror `layout_document` so element locations match the paged layout.
    let styles = styles.to_map().outside();
    let styles = StyleChain::new(&styles);
    let arenas = Arenas::default();
    let mut info = DocumentInfo::default();
    let mut locator = Locator::root().split();
    let mut pairs = (engine.library.routines.realize)(
        RealizationKind::Document { info: &mut info },
        &mut engine,
        &mut locator,
        &arenas,
        content,
        styles,
    )?;

    let geometry = page::geometry(&pairs, styles, paged);
    let mut conv = Converter { engine: &mut engine, paged_library, media: Vec::new(), par_tops: Vec::new(), measure_base: Location::new(0), placed: Default::default() };
    conv.placed = placed::index(&mut conv, paged);
    let items = conv.top_level_flow(&mut locator, &mut pairs, geometry.content_width())?;
    let resolved = flow::resolve(items);
    if resolved.drift > 0.5 {
        conv.warn(
            Span::detached(),
            &format!(
                "spacing smaller than line leading cannot be represented in Word; \
                 up to {:.1}pt of vertical drift",
                resolved.drift
            ),
        );
    }

    let pitch = dominant_pitch(&resolved.blocks).unwrap_or(14.4);
    let mut body = resolved.blocks;
    // Each page's first line starts at the top margin, so shift the margin by
    // the offset of the most common paragraph kind (or more, if the very
    // first element needs it); the first element takes up any remainder.
    let shift = resolved.top.min(dominant_offset(&conv.par_tops).unwrap_or(0.0)).min(0.0);
    let mut section = geometry.section(shift, resolved.top - shift, &mut body);
    let furniture = furniture::extract(&mut conv, paged, pitch);
    section.furniture = furniture.default;
    section.first_page_furniture = furniture.first;

    let mut doc = Document { section, body, media: conv.media };
    let book = conv.engine.world.book();
    let known: Vec<String> = book.families().map(|(family, _)| family.to_string()).collect();
    fonts::restore_family_names(&mut doc, &known);
    Ok(doc)
}

/// The most common paragraph top offset, at 0.01pt resolution.
fn dominant_offset(tops: &[f64]) -> Option<f64> {
    let mut counts: Vec<(i64, usize)> = Vec::new();
    for top in tops {
        let key = (top * 100.0).round() as i64;
        match counts.iter_mut().find(|(k, _)| *k == key) {
            Some((_, n)) => *n += 1,
            None => counts.push((key, 1)),
        }
    }
    counts.into_iter().max_by_key(|&(_, n)| n).map(|(key, _)| key as f64 / 100.0)
}

/// The most common exact line height among body paragraphs, weighted by
/// paragraph count. Furniture text uses it so that, whatever a renderer's
/// baseline placement, line numbers and body text shift identically.
fn dominant_pitch(blocks: &[Block]) -> Option<f64> {
    let mut counts: Vec<(i64, usize)> = Vec::new();
    collect_pitches(blocks, &mut counts);
    counts
        .into_iter()
        .max_by_key(|&(_, n)| n)
        .map(|(twips, _)| twips as f64 / 20.0)
}

fn collect_pitches(blocks: &[Block], counts: &mut Vec<(i64, usize)>) {
    for block in blocks {
        match block {
            Block::Paragraph(par) if par.inlines.iter().any(|i| !matches!(i, Inline::Drawing(_))) => {
                if let Some(line) = par.props.line_exact {
                    let key = crate::units::twips(line);
                    match counts.iter_mut().find(|(k, _)| *k == key) {
                        Some((_, n)) => *n += 1,
                        None => counts.push((key, 1)),
                    }
                }
            }
            Block::Paragraph(_) => {}
            Block::Table(table) => {
                for row in &table.rows {
                    for cell in &row.cells {
                        collect_pitches(&cell.blocks, counts);
                    }
                }
            }
        }
    }
}
