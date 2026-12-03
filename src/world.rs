//! A [`World`] implementation that loads project files from disk, packages
//! from the local cache or Typst Universe, and fonts from the system plus
//! Typst's embedded fonts.

use std::path::{Path, PathBuf};

use typst::diag::FileResult;
use typst::foundations::{Bytes, Datetime, Duration};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World};
use typst_kit::datetime::Time;
use typst_kit::downloader::SystemDownloader;
use typst_kit::files::{FileStore, FsRoot, SystemFiles};
use typst_kit::fonts::FontStore;
use typst_kit::packages::SystemPackages;

/// Options for constructing a [`SystemWorld`].
#[derive(Debug, Clone, Default)]
pub struct WorldOptions {
    /// Project root. Defaults to the input file's directory.
    pub root: Option<PathBuf>,
    /// Extra directories to scan for fonts.
    pub font_paths: Vec<PathBuf>,
    /// Skip system fonts (useful for reproducible tests).
    pub ignore_system_fonts: bool,
}

/// A world backed by the local file system.
pub struct SystemWorld {
    library: LazyHash<Library>,
    fonts: FontStore,
    files: FileStore<SystemFiles>,
    main: FileId,
    time: Time,
}

impl SystemWorld {
    /// Creates a world whose main file is `input`.
    pub fn new(input: &Path, options: &WorldOptions) -> Result<Self, String> {
        let input = input
            .canonicalize()
            .map_err(|err| format!("cannot read {}: {err}", input.display()))?;
        let root = match &options.root {
            Some(root) => root
                .canonicalize()
                .map_err(|err| format!("invalid root {}: {err}", root.display()))?,
            None => input.parent().map(Path::to_path_buf).unwrap_or_default(),
        };
        let vpath = VirtualPath::virtualize(&root, &input)
            .map_err(|_| format!("{} is outside the project root", input.display()))?;
        let main = RootedPath::new(VirtualRoot::Project, vpath).intern();

        let downloader = SystemDownloader::new(concat!("typst-docx/", env!("CARGO_PKG_VERSION")));
        let files = SystemFiles::new(FsRoot::new(root), SystemPackages::new(downloader));

        Ok(Self {
            library: LazyHash::new(Library::default()),
            fonts: load_fonts(options),
            files: FileStore::new(files),
            main,
            time: Time::system(),
        })
    }
}

fn load_fonts(options: &WorldOptions) -> FontStore {
    let mut fonts = FontStore::new();
    for path in &options.font_paths {
        fonts.extend(typst_kit::fonts::scan(path));
    }
    if !options.ignore_system_fonts {
        fonts.extend(typst_kit::fonts::system());
    }
    fonts.extend(typst_kit::fonts::embedded());
    fonts
}

impl World for SystemWorld {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }

    fn book(&self) -> &LazyHash<FontBook> {
        self.fonts.book()
    }

    fn main(&self) -> FileId {
        self.main
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        self.files.source(id)
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        self.files.file(id)
    }

    fn font(&self, index: usize) -> Option<Font> {
        self.fonts.font(index)
    }

    fn today(&self, offset: Option<Duration>) -> Option<Datetime> {
        self.time.today(offset)
    }
}

impl typst_kit::diagnostics::DiagnosticWorld for SystemWorld {
    fn name(&self, id: FileId) -> String {
        id.vpath().get_without_slash().to_string()
    }
}

/// Font metrics for the DOCX importer, read from the world's fonts.
impl crate::import::emit::metrics::FontMetrics for SystemWorld {
    fn line(&self, family: &str) -> Option<crate::import::emit::metrics::LineMetrics> {
        let index = self.book().select(&family.to_lowercase(), typst::text::FontVariant::default())?;
        let font = self.font(index)?;
        let face = ttf_parser::Face::parse(font.data(), font.index()).ok()?;
        let upem = f64::from(face.units_per_em());
        Some(crate::import::emit::metrics::LineMetrics {
            ascent: f64::from(face.ascender()) / upem,
            descent: -f64::from(face.descender()) / upem,
            gap: f64::from(face.line_gap()) / upem,
        })
    }

    fn width(&self, family: &str, bold: bool, italic: bool, text: &str) -> Option<f64> {
        use typst::text::{FontStyle, FontVariant, FontWeight};
        let variant = FontVariant {
            style: if italic { FontStyle::Italic } else { FontStyle::Normal },
            weight: if bold { FontWeight::BOLD } else { FontWeight::REGULAR },
            ..FontVariant::default()
        };
        let index = self.book().select(&family.to_lowercase(), variant)?;
        let font = self.font(index)?;
        let face = ttf_parser::Face::parse(font.data(), font.index()).ok()?;
        let upem = f64::from(face.units_per_em());
        let mut width = 0.0;
        for c in text.chars() {
            // Characters the font lacks come from a fallback font; symbols
            // like checkboxes are about an em wide.
            width += match face.glyph_index(c) {
                Some(glyph) => f64::from(face.glyph_hor_advance(glyph).unwrap_or(0)) / upem,
                None => 0.9,
            };
        }
        Some(width)
    }
}
