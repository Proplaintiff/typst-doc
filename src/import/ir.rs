//! The import model: a Word document after style resolution, ready to be
//! written as Typst. All lengths are in points.

/// Character formatting. Every field is optional so that layers (document
/// defaults, styles, direct formatting) can be overlaid; after resolution
/// the fields that matter are set.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RunProps {
    pub font: Option<String>,
    pub size: Option<f64>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strike: Option<bool>,
    /// Hex color without `#`.
    pub color: Option<String>,
    pub highlight: Option<String>,
    pub caps: Option<bool>,
    pub small_caps: Option<bool>,
    pub vert: Option<Vert>,
    /// Extra character spacing.
    pub spacing: Option<f64>,
    pub hidden: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vert {
    Baseline,
    Super,
    Sub,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

/// Word line spacing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LineSpacing {
    /// A multiple of the font's natural line height.
    Auto(f64),
    Exact(f64),
    AtLeast(f64),
}

/// A tab stop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TabStop {
    pub pos: f64,
    pub kind: TabKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabKind {
    Left,
    Center,
    Right,
    Decimal,
    Clear,
}

/// A border line.
#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    pub width: f64,
    pub color: Option<String>,
    pub double: bool,
}

/// Paragraph formatting, layered like [`RunProps`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParProps {
    pub align: Option<Align>,
    pub indent_left: Option<f64>,
    pub indent_right: Option<f64>,
    /// First-line indent; negative for a hanging indent.
    pub indent_first: Option<f64>,
    pub before: Option<f64>,
    pub after: Option<f64>,
    pub line: Option<LineSpacing>,
    pub contextual: Option<bool>,
    pub keep_next: Option<bool>,
    pub page_break_before: Option<bool>,
    pub outline: Option<u8>,
    /// Numbering instance and level.
    pub num: Option<(String, u8)>,
    pub tabs: Vec<TabStop>,
    pub border_top: Option<Option<Stroke>>,
    pub border_bottom: Option<Option<Stroke>>,
}

/// A section: page setup, page furniture and body.
#[derive(Debug, Clone, Default)]
pub struct Section {
    pub page: PageSetup,
    pub header: Furniture,
    pub footer: Furniture,
    pub body: Vec<Blk>,
    pub start: SectionStart,
    /// Whether the first page uses the first-page header and footer.
    pub title_page: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SectionStart {
    #[default]
    NextPage,
    Continuous,
    OddPage,
    EvenPage,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PageSetup {
    pub width: f64,
    pub height: f64,
    pub top: f64,
    pub bottom: f64,
    pub left: f64,
    pub right: f64,
    pub header: f64,
    pub footer: f64,
    pub columns: u32,
    pub column_gap: f64,
    /// Explicit column widths and the space after each (unequal columns).
    pub column_widths: Vec<(f64, f64)>,
}

impl Default for PageSetup {
    fn default() -> Self {
        Self {
            width: 612.0,
            height: 792.0,
            top: 72.0,
            bottom: 72.0,
            left: 72.0,
            right: 72.0,
            header: 36.0,
            footer: 36.0,
            columns: 1,
            column_gap: 36.0,
            column_widths: Vec::new(),
        }
    }
}

/// Header or footer content per page kind.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Furniture {
    pub default: Option<Vec<Blk>>,
    pub first: Option<Vec<Blk>>,
    pub even: Option<Vec<Blk>>,
}

/// A block-level element. (Paragraphs dominate documents, so boxing them
/// would not save memory.)
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum Blk {
    Par(Par),
    Table(Table),
    PageBreak,
    ColumnBreak,
}

/// A paragraph with resolved formatting.
#[derive(Debug, Clone, PartialEq)]
pub struct Par {
    pub props: ParProps,
    /// Resolved character formatting of the paragraph mark (its line
    /// height when empty).
    pub mark: RunProps,
    /// Heading level (0-based outline level).
    pub heading: Option<u8>,
    pub list: Option<ListItem>,
    pub inlines: Vec<Inl>,
}

/// The numbering of a list paragraph.
#[derive(Debug, Clone, PartialEq)]
pub struct ListItem {
    pub num_id: String,
    pub level: u8,
    /// `decimal`, `lowerLetter`, `bullet`, ...
    pub format: String,
    /// Word's level text, e.g. `%1.` or `%1.%2`.
    pub text: String,
    /// The item's number at this level.
    pub number: u32,
    /// The numbers of all levels up to this one (for multi-level labels).
    pub numbers: Vec<u32>,
    pub formats: Vec<String>,
    /// Formatting of the label (paragraph mark plus the level's own).
    pub props: RunProps,
}

/// Inline content.
#[derive(Debug, Clone, PartialEq)]
pub enum Inl {
    Text { text: String, props: RunProps },
    Break,
    Tab { props: RunProps },
    PageBreak,
    ColumnBreak,
    Field { kind: FieldKind, props: RunProps },
    Image(Image),
    Float(Float),
    Footnote(Vec<Blk>),
    Link { url: String, inlines: Vec<Inl> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKind {
    Page,
    NumPages,
}

/// An image file extracted into the output's media folder.
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    /// Path relative to the Typst file, or `None` if the format is not
    /// supported by Typst.
    pub path: Option<String>,
    pub width: f64,
    pub height: f64,
}

/// Content anchored outside the text flow.
#[derive(Debug, Clone, PartialEq)]
pub struct Float {
    pub x: Pos,
    pub y: Pos,
    pub width: f64,
    pub height: f64,
    pub kind: FloatKind,
    pub behind: bool,
}

/// A floating position along one axis.
#[derive(Debug, Clone, PartialEq)]
pub struct Pos {
    pub from: Rel,
    pub offset: f64,
    /// Alignment instead of an offset (`left`, `center`, `right`, `top`...).
    pub align: Option<String>,
}

/// What a floating position is relative to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rel {
    Page,
    Margin,
    /// The paragraph, line or character containing the anchor.
    Text,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FloatKind {
    Image(Image),
    Line { dx: f64, dy: f64, stroke: Stroke },
    Rect { fill: Option<String>, stroke: Option<Stroke> },
    TextBox { blocks: Vec<Blk>, inset: [f64; 4], fill: Option<String>, stroke: Option<Stroke> },
    Group(Vec<Float>),
}

/// A table.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    pub columns: Vec<f64>,
    pub rows: Vec<Row>,
    pub align: Align,
    pub indent: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub cells: Vec<Cell>,
    /// Row height: exact, or a minimum.
    pub height: Option<f64>,
    pub exact: bool,
    pub header: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub blocks: Vec<Blk>,
    pub colspan: usize,
    pub rowspan: usize,
    pub fill: Option<String>,
    /// Top, right, bottom, left.
    pub borders: [Option<Stroke>; 4],
    /// Top, right, bottom, left.
    pub margins: [f64; 4],
    pub valign: VAlign,
    /// Continuation of a vertical merge; dropped when writing.
    pub merged: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VAlign {
    #[default]
    Top,
    Center,
    Bottom,
}

macro_rules! overlay {
    ($self:ident, $other:ident, $($field:ident),*) => {
        $(if $other.$field.is_some() { $self.$field = $other.$field.clone(); })*
    };
}

impl RunProps {
    /// Applies the properties set in `other` on top of these.
    pub fn overlay(&mut self, other: &RunProps) {
        overlay!(self, other, font, size, bold, italic, underline, strike, color, highlight, caps, small_caps, vert, spacing, hidden);
    }

    pub fn is_bold(&self) -> bool {
        self.bold.unwrap_or(false)
    }

    pub fn is_italic(&self) -> bool {
        self.italic.unwrap_or(false)
    }

    pub fn size_pt(&self) -> f64 {
        self.size.unwrap_or(10.0)
    }
}

impl ParProps {
    /// Applies the properties set in `other` on top of these.
    pub fn overlay(&mut self, other: &ParProps) {
        overlay!(
            self, other, align, indent_left, indent_right, indent_first, before, after, line, contextual,
            keep_next, page_break_before, outline, num, border_top, border_bottom
        );
        for tab in &other.tabs {
            self.tabs.retain(|t| (t.pos - tab.pos).abs() > 0.01);
            if tab.kind != TabKind::Clear {
                self.tabs.push(*tab);
            }
        }
        self.tabs.sort_by(|a, b| a.pos.total_cmp(&b.pos));
    }
}

impl Par {
    /// Whether the paragraph has no visible content.
    pub fn is_empty(&self) -> bool {
        self.inlines.iter().all(|i| match i {
            Inl::Text { text, props } => text.is_empty() || props.hidden == Some(true),
            Inl::Float(_) => true,
            _ => false,
        })
    }
}
