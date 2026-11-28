//! `typst-docx`: compile a Typst file to a Word document.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use typst::diag::SourceDiagnostic;
use typst_docx::world::{SystemWorld, WorldOptions};
use typst_kit::diagnostics::{DiagnosticFormat, emit, termcolor};

/// Compiles a Typst document to DOCX.
#[derive(Debug, Parser)]
#[command(version, about)]
struct Args {
    /// The Typst file to compile.
    input: PathBuf,
    /// Output path. Defaults to the input with a `.docx` extension.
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
    /// Also write Typst's own PDF next to the output, for comparison.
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

fn print_diagnostics(world: &SystemWorld, diagnostics: &[SourceDiagnostic]) {
    let mut stderr = termcolor::StandardStream::stderr(termcolor::ColorChoice::Auto);
    if let Err(err) = emit(&mut stderr, world, diagnostics, DiagnosticFormat::Human) {
        eprintln!("failed to print diagnostics: {err}");
    }
}
