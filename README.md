# typst-docx

Compiles Typst documents to Word (`.docx`) using the real Typst compiler, with
page-accurate layout. It is built for formats where position matters, such as
pleading paper with numbered lines, rules and footers, and it keeps the body
editable in Word.

```bash
cargo run --release -- input.typ                 # writes input.docx
cargo run --release -- input.typ -o out.docx --pdf   # also writes Typst's PDF for comparison
```

Options: `--root <dir>`, `--font-path <dir>` (repeatable), `--ignore-system-fonts`.

## How it works

1. **The real Typst compiler.** `DocxDocument` implements Typst's `Output`
   trait, so `typst::compile` evaluates the document normally: packages, show
   and set rules, counters, citations. Each iteration produces both the paged
   layout and the Word model.
2. **Body → editable Word structure** (`src/convert/`). Realized content is
   converted into paragraphs and tables. For DOCX, a copy of the standard
   library replaces the native rules for grid, table, line, list and enum, so
   those elements arrive structured instead of as opaque layout callbacks
   (`src/library.rs`).
3. **Exact vertical positions** (`src/convert/flow.rs`). Typst's spacing rules
   (weak spacing collapsing, trimming at container edges) are reproduced. Each
   paragraph gets an *exact* Word line height (Typst line height plus leading),
   and every gap is converted using a measured renderer constant: the baseline
   sits at 80% of an exact-height line. This puts Word baselines where Typst
   put them.
4. **Page furniture from the finished layout** (`src/convert/furniture.rs`).
   Background, header and footer are taken from Typst's laid-out pages (marked
   by artifact tags) and become page-anchored Word shapes and text boxes in the
   header. Lines and rectangles become native shapes, text stays editable, and
   anything else is embedded as a transparent picture. Text that changes with
   the page number between page 1 and page 2 becomes a Word `PAGE` field.
5. **Named styles** (`src/ooxml/styles.rs`). `Normal` takes the font, size,
   spacing and alignment most body text uses, and each heading level gets a
   `Heading N` style. Paragraphs name their style and write only what differs
   from it, so changing `Normal` in Word restyles the body. Line positions are
   unchanged.
6. **Fallback.** Content with no Word equivalent is laid out by Typst and
   embedded as a PNG, with a warning, so nothing silently disappears.

## Accuracy

`tests/tools/compare.py` compares every text line of Typst's PDF with a PDF
rendered from the `.docx` by LibreOffice:

```bash
cargo run --release -- tests/fixtures/grid-pleading.typ -o /tmp/gp.docx --pdf
soffice --headless --convert-to pdf --outdir /tmp /tmp/gp.docx
python3 tests/tools/compare.py /tmp/gp.typst.pdf /tmp/gp.pdf
```

| Fixture | Largest vertical difference |
|---|---|
| `grid-pleading.typ` (3 pages: headings, list, caption table, page fields) | 0.0 pt |
| `california-pleading.typ` | 0.8 pt (signature rule), everything else ≤ 0.3 pt |

Lines reported as `MISSING` are lines where Word broke the text in a different
place. Typst uses optimal line breaking and hyphenation, while Word fills each
line greedily, so a justified paragraph can wrap one word differently. Lines
still sit on the same baselines.

The renderer constants were measured with LibreOffice, which deliberately
copies Word's layout rules for DOCX. They have not been confirmed in
Microsoft Word itself yet. The calibration examples
(`examples/calibrate.rs`, `examples/calibrate_table.rs`) write test documents
for checking any renderer.

## Writing Typst that stays on the numbered lines

Typst follows your source exactly, so the Typst file must itself be on the
grid. `tests/fixtures/grid-pleading.typ` shows the approach:

- Give lines a fixed height with length-based text edges:
  `set text(top-edge: 17pt, bottom-edge: -7pt)` plus `set par(leading: 0pt,
  spacing: 0pt)` gives exactly 24pt per line. Font-metric edges (`"ascender"`)
  do not.
- Single-spaced blocks (12pt lines) must take up whole grid steps; give them a
  height that is a multiple of 24pt.
- In Typst 0.15, a `block` with automatic width shrinks to fit its content,
  so `block[#align(center)[...]]` does **not** center within the page. Put
  `align` outside the block or give the block `width: 100%`.
  `california-pleading.typ` has this problem in its court title and signature
  block; the converter faithfully reproduces Typst's output.

## Supported

- Page size and margins
- Background, header and footer: lines, rectangles, text, page-number fields,
  first page differing from later pages
- Paragraphs: alignment, justification, first-line and hanging indents, exact
  leading, smart quotes, bold, italic, underline, strikethrough, color, font
  and size
- Horizontal spacing (`h`), including `h(1fr)` as a right tab
- Line breaks, page breaks, headings (outline levels)
- Blocks: width, height, inset, stroke, fill, breakable
- Grids and tables: fixed/fr/auto columns, gutters, colspans, rowspans,
  per-cell stroke/inset/fill/alignment, tables inside styled blocks
- Bullet and numbered lists, including nested markers and custom numbering
- Horizontal lines
- Absolutely placed content (`place`) in the body: taken from Typst's layout
  and written as editable, page-anchored text boxes and shapes on the same
  page, so forms built from `place` keep their exact positions
- Page numbers in arabic, roman or letter style (as `PAGE` fields)
- `context`, counters and queries inside nested content see their real page.
  Nested content uses Typst's measurement mode to borrow locations from the
  paged layout.

**Not yet:** footnotes, math (falls back to an image), floating `place`
(positioned, but the space Typst reserves for it is not),
page configuration changes mid-document (Word sections), images as native
pictures (fall back to PNG), `grid.hline`/`vline`, columns, odd/even headers.
Headers and footers whose text changes after page 2 for reasons other than
the page number (for example, running section titles) are frozen at page 2.

## Development

```bash
cargo test
cargo clippy --all-targets
```

Layout: `src/world.rs` (file, font and package access), `src/output.rs`
(Typst `Output`), `src/library.rs` (DOCX realization rules), `src/convert/`
(Typst → model), `src/model.rs` (format-neutral Word model), `src/ooxml/`
(model → `.docx`).
