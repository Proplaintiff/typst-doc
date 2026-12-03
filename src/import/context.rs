//! Shared state while reading a package: styles, numbering, media and the
//! relationships of the part being read.

use std::collections::{BTreeSet, HashMap};

use super::ir::{Blk, ParProps, RunProps};
use super::numbering::Numbering;
use super::package::{Package, Rel};
use super::styles::Styles;

/// Maximum nesting of containers (content controls, tables, text boxes)
/// read; deeper content is skipped instead of overflowing the stack.
const MAX_DEPTH: usize = 48;

/// Image formats Typst can load.
const TYPST_IMAGE_FORMATS: [&str; 6] = ["png", "jpg", "jpeg", "gif", "svg", "webp"];

pub struct Ctx<'p> {
    pub pkg: &'p Package,
    pub styles: Styles,
    pub numbering: Numbering,
    /// Relationships of the part being read.
    pub rels: HashMap<String, Rel>,
    /// Output media files: path relative to the Typst file, and bytes.
    pub media: Vec<(String, Vec<u8>)>,
    media_paths: HashMap<String, Option<String>>,
    pub media_dir: String,
    pub footnotes: HashMap<String, Vec<Blk>>,
    pub endnotes: HashMap<String, Vec<Blk>>,
    /// Table style layers of the enclosing tables.
    pub table_layers: Vec<(ParProps, RunProps)>,
    warnings: BTreeSet<String>,
    depth: usize,
}

impl<'p> Ctx<'p> {
    pub fn new(pkg: &'p Package, styles: Styles, numbering: Numbering, media_dir: String) -> Self {
        Self {
            pkg,
            styles,
            numbering,
            rels: HashMap::new(),
            media: Vec::new(),
            media_paths: HashMap::new(),
            media_dir,
            footnotes: HashMap::new(),
            endnotes: HashMap::new(),
            table_layers: Vec::new(),
            warnings: BTreeSet::new(),
            depth: 0,
        }
    }

    /// Runs `f` one nesting level deeper, or returns `None` (with a
    /// warning) when the document nests too deeply.
    pub fn nested<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> Option<R> {
        if self.depth >= MAX_DEPTH {
            self.warn("content nested too deeply was skipped");
            return None;
        }
        self.depth += 1;
        let out = f(self);
        self.depth -= 1;
        Some(out)
    }

    /// Records a warning (each distinct message once).
    pub fn warn(&mut self, message: impl Into<String>) {
        self.warnings.insert(message.into());
    }

    pub fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings).into_iter().collect()
    }

    /// The URL of an external relationship (hyperlinks).
    pub fn external_url(&self, id: &str) -> Option<String> {
        self.rels.get(id).filter(|r| r.external).map(|r| r.target.clone())
    }

    /// Extracts the image a relationship points to and returns its output
    /// path, or `None` if Typst cannot load the format.
    pub fn media_path(&mut self, id: &str) -> Option<String> {
        let rel = self.rels.get(id)?.clone();
        if rel.external {
            self.warn("linked (not embedded) images were skipped");
            return None;
        }
        if let Some(path) = self.media_paths.get(&rel.target) {
            return path.clone();
        }
        let ext = rel.target.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        let path = match self.pkg.get(&rel.target) {
            Some(bytes) if TYPST_IMAGE_FORMATS.contains(&ext.as_str()) => {
                let name = sanitize(rel.target.rsplit('/').next().unwrap_or("image"));
                let (stem, ext) = name.rsplit_once('.').unwrap_or((name.as_str(), ""));
                let mut path = format!("{}/{name}", self.media_dir);
                let mut n = 1;
                // Case-insensitive, for case-insensitive file systems.
                while self.media.iter().any(|(p, _)| p.eq_ignore_ascii_case(&path)) {
                    n += 1;
                    path = format!("{}/{stem}-{n}.{ext}", self.media_dir);
                }
                self.media.push((path.clone(), bytes.to_vec()));
                Some(path)
            }
            Some(_) => {
                self.warn(format!("images in .{ext} format are not supported by Typst and were replaced by boxes"));
                None
            }
            None => {
                self.warn(format!("missing image part {}", rel.target));
                None
            }
        };
        self.media_paths.insert(rel.target, path.clone());
        path
    }

    /// Runs `f` with the relationships of another part.
    pub fn with_part<R>(&mut self, part: &str, f: impl FnOnce(&mut Self) -> R) -> R {
        let saved = std::mem::replace(&mut self.rels, self.pkg.rels(part));
        let out = f(self);
        self.rels = saved;
        out
    }
}

/// Keeps file names portable and safe inside the media folder.
fn sanitize(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' })
        .collect();
    let clean = clean.trim_start_matches('.');
    if clean.is_empty() { "image".into() } else { clean.to_string() }
}
