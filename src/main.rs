//! `typst-docx`: compile a Typst file to a Word document, or convert a Word
//! document to Typst.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use typst::diag::SourceDiagnostic;
use typst_docx::world::{SystemWorld, WorldOptions};
use typst_kit::diagnostics::{DiagnosticFormat, emit, termcolor};

/// Compiles a Typst document to DOCX, or converts a DOCX document to Typst.
#[derive(Debug, Parser)]
#[command(version, about)]
struct Args {
    /// The Typst file to compile, or the Word file to convert.
    input: PathBuf,
    /// Output path. Defaults to the input with a `.docx` (or `.typ`)
    /// extension.
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// Project root for absolute paths. Defaults to the input's directory.
    #[arg(long)]
    root: Option<PathBuf>,
    /// Additional directories to search for fonts.
    #[arg(long = "font-path")]
    font_paths: Vec<PathBuf>,
    /// Do not use system fonts.
    #[arg(long)]
    ignore_system_fonts: bool,
    /// Also write Typst's own PDF next to the output, for comparison. When
    /// converting from Word, compiles the result and writes its PDF.
    #[arg(long)]
    pdf: bool,
}

fn main() -> ExitCode {
    let args = Args::parse();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            if !message.is_empty() {
                eprintln!("error: {message}");
            }
            ExitCode::FAILURE
        }
    }
}

fn run(args: &Args) -> Result<(), String> {
    let options = WorldOptions {
        root: args.root.clone(),
        font_paths: args.font_paths.clone(),
        ignore_system_fonts: args.ignore_system_fonts,
    };
    let is_docx = args.input.extension().is_some_and(|e| e.eq_ignore_ascii_case("docx"));
    if is_docx {
        return import(args, &options);
    }
    let compiled = typst_docx::compile_file(&args.input, &options)?;
    let world = &compiled.world;
    print_diagnostics(world, &compiled.warnings);
    let doc = compiled.document.as_ref().map_err(|errors| {
        print_diagnostics(world, errors);
        String::new()
    })?;

    let out = args.output.clone().unwrap_or_else(|| args.input.with_extension("docx"));
    let bytes = typst_docx::ooxml::write_docx(&doc.model)?;
    std::fs::write(&out, bytes).map_err(|err| format!("cannot write {}: {err}", out.display()))?;

    if args.pdf {
        let pdf = typst_pdf::pdf(&doc.paged, &typst_pdf::PdfOptions::default())
            .map_err(|errors| {
                print_diagnostics(world, &errors);
                "PDF export failed".to_string()
            })?;
        let path = out.with_extension("typst.pdf");
        std::fs::write(&path, pdf).map_err(|err| format!("cannot write {}: {err}", path.display()))?;
    }
    Ok(())
}

/// Converts a Word document to Typst, extracting images next to it.
fn import(args: &Args, options: &WorldOptions) -> Result<(), String> {
    let bytes = std::fs::read(&args.input).map_err(|err| format!("cannot read {}: {err}", args.input.display()))?;
    let out = args.output.clone().unwrap_or_else(|| args.input.with_extension("typ"));
    let stem = out.file_stem().and_then(|s| s.to_str()).unwrap_or("document");
    let media_dir = format!("{stem}-media");
    // Fonts only: the world's main file is never compiled.
    let fonts = SystemWorld::new(&args.input, options)?;
    let source_name = args.input.file_name().and_then(|n| n.to_str()).unwrap_or("a Word document").to_string();
    let imported = typst_docx::import::import_docx(
        &bytes,
        &typst_docx::import::ImportOptions { metrics: &fonts, media_dir, source_name },
    )?;
    for warning in &imported.warnings {
        eprintln!("warning: {warning}");
    }
    let dir = out.parent().map(PathBuf::from).unwrap_or_default();
    for (path, data) in &imported.media {
        let target = dir.join(path);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|err| format!("cannot create {}: {err}", parent.display()))?;
        }
        std::fs::write(&target, data).map_err(|err| format!("cannot write {}: {err}", target.display()))?;
    }
    std::fs::write(&out, &imported.source).map_err(|err| format!("cannot write {}: {err}", out.display()))?;

    if args.pdf {
        let compiled = typst_docx::compile_pages(&out, options)?;
        print_diagnostics(&compiled.world, &compiled.warnings);
        let doc = compiled.document.as_ref().map_err(|errors| {
            print_diagnostics(&compiled.world, errors);
            "the converted Typst file does not compile".to_string()
        })?;
        let pdf = typst_pdf::pdf(doc, &typst_pdf::PdfOptions::default()).map_err(|errors| {
            print_diagnostics(&compiled.world, &errors);
            "PDF export failed".to_string()
        })?;
        let path = out.with_extension("pdf");
        std::fs::write(&path, pdf).map_err(|err| format!("cannot write {}: {err}", path.display()))?;
    }
    Ok(())
}

fn print_diagnostics(world: &SystemWorld, diagnostics: &[SourceDiagnostic]) {
    let mut stderr = termcolor::StandardStream::stderr(termcolor::ColorChoice::Auto);
    if let Err(err) = emit(&mut stderr, world, diagnostics, DiagnosticFormat::Human) {
        eprintln!("failed to print diagnostics: {err}");
    }
}
