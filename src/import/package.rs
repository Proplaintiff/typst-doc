//! The OPC package of a `.docx`: its parts and relationships.

use std::collections::HashMap;
use std::io::{Cursor, Read};

use super::xml::{NodeExt, PKG_RELS};

/// Most parts are small; refuse anything absurd (zip bombs).
const MAX_PART_SIZE: u64 = 256 * 1024 * 1024;

/// The most a whole package may inflate to.
const MAX_TOTAL_SIZE: u64 = 1024 * 1024 * 1024;

/// All parts of a package, by normalized path (no leading slash).
pub struct Package {
    parts: HashMap<String, Vec<u8>>,
}

/// A relationship from one part to another part or an external target.
#[derive(Debug, Clone)]
pub struct Rel {
    /// The last segment of the relationship type, e.g. `image` or `header`.
    pub kind: String,
    /// The resolved part path, or the URL for external targets.
    pub target: String,
    pub external: bool,
}

impl Package {
    /// Reads all parts of a zip package.
    pub fn open(bytes: &[u8]) -> Result<Self, String> {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
            .map_err(|err| format!("not a Word document (invalid zip): {err}"))?;
        let mut parts = HashMap::new();
        let mut total: u64 = 0;
        for i in 0..zip.len() {
            let mut file = zip.by_index(i).map_err(|err| format!("corrupt package: {err}"))?;
            if file.is_dir() {
                continue;
            }
            if file.size() > MAX_PART_SIZE {
                return Err(format!("part {} is too large", file.name()));
            }
            // The declared size is not trusted: reading is capped instead.
            let mut data = Vec::new();
            file.by_ref()
                .take(MAX_PART_SIZE)
                .read_to_end(&mut data)
                .map_err(|err| format!("cannot read {}: {err}", file.name()))?;
            total += data.len() as u64;
            if total > MAX_TOTAL_SIZE {
                return Err("the document is too large to convert".into());
            }
            parts.insert(normalize(file.name()), data);
        }
        Ok(Self { parts })
    }

    /// The raw bytes of a part.
    pub fn get(&self, path: &str) -> Option<&[u8]> {
        self.parts.get(&normalize(path)).map(Vec::as_slice)
    }

    /// A part decoded as UTF-8 text (with any byte-order mark removed).
    pub fn text(&self, path: &str) -> Option<String> {
        let bytes = self.get(path)?;
        let text = String::from_utf8_lossy(bytes);
        Some(text.trim_start_matches('\u{feff}').to_string())
    }

    /// The relationships of `part` (empty if it has none).
    pub fn rels(&self, part: &str) -> HashMap<String, Rel> {
        let (dir, name) = split(part);
        let path = if dir.is_empty() { format!("_rels/{name}.rels") } else { format!("{dir}/_rels/{name}.rels") };
        let Some(text) = self.text(&path) else { return HashMap::new() };
        let Ok(doc) = super::xml::parse(&text) else { return HashMap::new() };
        let mut out = HashMap::new();
        for rel in doc.root_element().children_named(PKG_RELS, "Relationship") {
            let (Some(id), Some(target)) = (rel.attribute("Id"), rel.attribute("Target")) else { continue };
            let kind = rel.attribute("Type").unwrap_or("").rsplit('/').next().unwrap_or("").to_string();
            let external = rel.attribute("TargetMode") == Some("External");
            let target = if external { target.to_string() } else { resolve(dir, target) };
            out.insert(id.to_string(), Rel { kind, target, external });
        }
        out
    }

    /// The path of the main document part.
    pub fn main_document(&self) -> Result<String, String> {
        let rels = self.rels("");
        rels.values()
            .find(|rel| rel.kind == "officeDocument")
            .map(|rel| rel.target.clone())
            .or_else(|| self.get("word/document.xml").map(|_| "word/document.xml".to_string()))
            .ok_or_else(|| "no main document part found".to_string())
    }

    /// The first related part of `kind` (e.g. `styles`), if any.
    pub fn related(&self, part: &str, kind: &str) -> Option<String> {
        self.rels(part).into_values().find(|rel| rel.kind == kind && !rel.external).map(|rel| rel.target)
    }
}

fn normalize(path: &str) -> String {
    path.trim_start_matches('/').replace('\\', "/")
}

/// Splits a part path into its directory and file name.
fn split(part: &str) -> (&str, &str) {
    match part.rfind('/') {
        Some(i) => (&part[..i], &part[i + 1..]),
        None => ("", part),
    }
}

/// Resolves a relative target against the directory of its source part.
fn resolve(dir: &str, target: &str) -> String {
    let mut segments: Vec<&str> = if target.starts_with('/') {
        Vec::new()
    } else {
        dir.split('/').filter(|s| !s.is_empty()).collect()
    };
    for segment in target.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            s => segments.push(s),
        }
    }
    segments.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_relative_targets() {
        assert_eq!(resolve("word", "media/image1.png"), "word/media/image1.png");
        assert_eq!(resolve("word", "../customXml/item1.xml"), "customXml/item1.xml");
        assert_eq!(resolve("word", "/word/styles.xml"), "word/styles.xml");
        assert_eq!(resolve("", "word/document.xml"), "word/document.xml");
    }
}
