//! Format-neutral intermediate model of a Word document.
//!
//! The converter builds this model from Typst content; the OOXML writer turns
//! it into XML. All lengths are in points.

/// A complete document: one section of body content plus page furniture.
#[derive(Debug, Clone, Default)]
pub struct Document {
    pub section: Section,
    pub body: Vec<Block>,
    /// Embedded media referenced by pictures, in order of `MediaId`.
    pub media: Vec<Media>,
}

/// Page geometry and the content repeated on every page.
#[derive(Debug, Clone, Default)]
pub struct Section {
    pub page_width: f64,
    pub page_height: f64,
    pub margin: Sides,
    /// Distance from the page top to the header area.
    pub header_distance: f64,
    /// Distance from the page bottom to the footer area.
    pub footer_distance: f64,
    /// Absolutely positioned page furniture (rules, line numbers, footer
    /// text), anchored to the page and repeated via the default header.
    pub furniture: Vec<Drawing>,
    /// Furniture for the first page when it differs from later pages.
    pub first_page_furniture: Option<Vec<Drawing>>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Sides {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

/// A body-level element.
#[derive(Debug, Clone)]
pub enum Block {
    Paragraph(Paragraph),
    Table(Table),
}

#[derive(Debug, Clone, Default)]
pub struct Paragraph {
    pub props: ParProps,
    pub inlines: Vec<Inline>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

#[derive(Debug, Clone, Default)]
pub struct ParProps {
    pub align: Align,
    /// Exact line height. `None` lets Word pick single spacing.
    pub line_exact: Option<f64>,
    pub space_before: f64,
    pub space_after: f64,
    pub indent_left: f64,
    pub indent_right: f64,
    /// Positive for a first-line indent, negative for a hanging indent.
    pub indent_first: f64,
    pub keep_lines: bool,
    pub keep_next: bool,
    pub page_break_before: bool,
    pub border_top: Option<Border>,
    /// Outline level for headings (0-based), so Word's navigation sees them.
    pub outline_level: Option<u8>,
    /// Right-aligned tab stops, used to emulate `h(1fr)`.
    pub right_tabs: Vec<f64>,
    /// Run properties of the paragraph mark (affects empty paragraphs).
    pub mark: RunProps,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Border {
    pub width: f64,
    pub color: Rgb,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub const BLACK: Rgb = Rgb(0, 0, 0);

    pub fn hex(self) -> String {
        format!("{:02X}{:02X}{:02X}", self.0, self.1, self.2)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RunProps {
    pub font: Option<String>,
    pub size: Option<f64>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub color: Option<Rgb>,
    /// Extra character spacing (used to emulate fixed horizontal space).
    pub spacing: Option<f64>,
    pub vert_align: Option<VertAlign>,
    /// Baseline raise in points (positive = up), without affecting layout.
    pub raise: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VertAlign {
    Superscript,
    Subscript,
}

#[derive(Debug, Clone)]
pub enum Inline {
    Text { text: String, props: RunProps },
    Break,
    Tab { props: RunProps },
    /// A field such as `PAGE`, with the text shown before Word updates it.
    Field { instr: String, shown: String, props: RunProps },
    Picture(Picture),
    /// An anchored drawing attached to this paragraph.
    Drawing(Drawing),
}

/// Media bytes embedded in the package.
#[derive(Debug, Clone)]
pub struct Media {
    pub data: Vec<u8>,
    pub ext: &'static str,
}

/// An inline picture referencing `Document::media[media]`.
#[derive(Debug, Clone, Copy)]
pub struct Picture {
    pub media: usize,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone)]
pub struct Table {
    pub columns: Vec<f64>,
    pub rows: Vec<Row>,
    pub align: Align,
    /// Keep the whole table on one page.
    pub keep_together: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Row {
    /// Exact row height, including cell margins.
    pub height_exact: Option<f64>,
    /// Minimum row height.
    pub height_min: Option<f64>,
    pub cant_split: bool,
    pub cells: Vec<Cell>,
}

#[derive(Debug, Clone, Default)]
pub struct Cell {
    pub blocks: Vec<Block>,
    pub borders: CellBorders,
    pub margin: Sides,
    pub col_span: usize,
    pub fill: Option<Rgb>,
    pub valign: VAlign,
    pub v_merge: Option<VMerge>,
}

/// Vertical merging for row-spanning cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VMerge {
    /// The first (top) cell of a row span.
    Restart,
    /// A cell covered by the span above.
    Continue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VAlign {
    #[default]
    Top,
    Center,
    Bottom,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CellBorders {
    pub top: Option<Border>,
    pub right: Option<Border>,
    pub bottom: Option<Border>,
    pub left: Option<Border>,
}

/// An absolutely positioned drawing, relative to the page's top-left corner.
#[derive(Debug, Clone)]
pub enum Drawing {
    Line {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        stroke: Border,
    },
    Rect {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        fill: Option<Rgb>,
        stroke: Option<Border>,
    },
    /// A borderless, non-wrapping text box whose single paragraph has the
    /// given exact line height.
    TextBox {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        line_exact: f64,
        inlines: Vec<Inline>,
    },
    Picture {
        x: f64,
        y: f64,
        picture: Picture,
    },
}
