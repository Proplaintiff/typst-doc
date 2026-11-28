//! The DOCX compilation output.

use typst::diag::SourceResult;
use typst::engine::Engine;
use typst::foundations::{Content, Output, StyleChain, Target};
use typst::introspection::Introspector;
use typst_layout::PagedDocument;

use crate::model::Document;

/// A compiled DOCX document. It carries the paged layout too: page furniture
/// is taken from it and its introspector drives Typst's fixpoint iteration,
/// so counters and references resolve exactly as in PDF export.
pub struct DocxDocument {
    pub paged: PagedDocument,
    pub model: Document,
}

impl Output for DocxDocument {
    fn target() -> Target {
        Target::Paged
    }

    fn create(engine: &mut Engine, content: &Content, styles: StyleChain) -> SourceResult<Self> {
        let paged = typst_layout::layout_document(engine, content, styles)?;
        let model = crate::convert::convert(engine, content, styles, &paged)?;
        Ok(Self { paged, model })
    }

    fn introspector(&self) -> &dyn Introspector {
        Output::introspector(&self.paged)
    }
}
