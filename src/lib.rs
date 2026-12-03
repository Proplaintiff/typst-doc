//! Typst to DOCX compiler.
//!
//! Compiles a Typst document with the real Typst compiler and writes a Word
//! file: body content as editable paragraphs and tables, page furniture as
//! page-anchored drawings.

pub mod convert;
pub mod import;
pub mod library;
pub mod model;
pub mod ooxml;
pub mod output;
pub mod units;
pub mod world;

pub use output::DocxDocument;

use std::path::Path;

use typst::diag::{SourceDiagnostic, Warned};
use world::{SystemWorld, WorldOptions};

/// The result of compiling a file: the document (if successful) and all
/// diagnostics, together with the world needed to render them.
pub struct Compiled {
    pub world: SystemWorld,
    pub document: Result<DocxDocument, Vec<SourceDiagnostic>>,
    pub warnings: Vec<SourceDiagnostic>,
}

/// Compiles a Typst file for DOCX output.
pub fn compile_file(input: &Path, options: &WorldOptions) -> Result<Compiled, String> {
    let world = SystemWorld::new(input, options)?;
    let Warned { output, warnings } = typst::compile::<DocxDocument>(&world);
    Ok(Compiled {
        document: output.map_err(|errors| errors.to_vec()),
        warnings: warnings.to_vec(),
        world,
    })
}

/// The result of compiling a file to pages only.
pub struct CompiledPages {
    pub world: SystemWorld,
    pub document: Result<typst_layout::PagedDocument, Vec<SourceDiagnostic>>,
    pub warnings: Vec<SourceDiagnostic>,
}

/// Compiles a Typst file to pages (for PDF output), without DOCX conversion.
pub fn compile_pages(input: &Path, options: &WorldOptions) -> Result<CompiledPages, String> {
    let world = SystemWorld::new(input, options)?;
    let Warned { output, warnings } = typst::compile::<typst_layout::PagedDocument>(&world);
    Ok(CompiledPages {
        document: output.map_err(|errors| errors.to_vec()),
        warnings: warnings.to_vec(),
        world,
    })
}
