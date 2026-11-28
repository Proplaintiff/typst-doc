//! Compiles a Typst file to PDF with the stock pipeline (for comparisons).
use typst_docx::world::{SystemWorld, WorldOptions};

fn main() {
    let mut args = std::env::args().skip(1);
    let input = std::path::PathBuf::from(args.next().expect("input"));
    let output = args.next().expect("output");
    let world = SystemWorld::new(&input, &WorldOptions::default()).unwrap();
    let doc = typst::compile::<typst_layout::PagedDocument>(&world).output.expect("compile");
    std::fs::write(output, typst_pdf::pdf(&doc, &Default::default()).expect("pdf")).unwrap();
}
