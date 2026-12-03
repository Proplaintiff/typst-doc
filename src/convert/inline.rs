//! Inline-level conversion: text runs, spaces, breaks and horizontal spacing.

use typst::diag::SourceResult;
use typst::foundations::{Content, Resolve, StyleChain};
use typst::introspection::{Locator, SplitLocator, TagElem};
use typst::layout::{BoxElem, HElem, Sizing, Spacing};
use typst::routines::{Arenas, FragmentKind, Pair};
use typst::text::{
    LinebreakElem, SmartQuoteElem, SmartQuoter, SmartQuotes, SpaceElem, TextElem,
};

use super::Converter;
use super::block::spacing_amount;
use super::text::{line_metrics, run_props};
use crate::model::{Inline, RunProps};

/// Box padding narrower than this is ignored.
const MIN_BOX_REST: f64 = 0.01;

/// The converted inline content of one paragraph.
#[derive(Debug, Default)]
pub struct InlineOut {
    pub inlines: Vec<Inline>,
    /// Horizontal space at the very end (moved into the right indent by
    /// right/center-aligned paragraphs, where Word ignores trailing spaces).
    pub trailing: f64,
    /// Whether fractional horizontal spacing (`h(1fr)`) occurred.
    pub fr: bool,
}

/// A piece of inline output before trailing spacing is resolved.
enum Piece {
    Inline(Inline),
    /// Horizontal space: amount and the run properties around it.
    Space(f64, RunProps, f64),
}

impl Converter<'_, '_> {
    /// Converts inline pairs of a paragraph `width` points wide.
    pub fn inlines(
        &mut self,
        locator: &mut SplitLocator,
        pairs: &[Pair],
        width: f64,
    ) -> SourceResult<InlineOut> {
        let mut pieces = Vec::new();
        let mut quoter = SmartQuoter::new();
        let mut fr = false;
        self.collect(locator, pairs, width, &mut pieces, &mut quoter, &mut fr)?;
        Ok(finish(pieces, fr))
    }

    fn collect(
        &mut self,
        locator: &mut SplitLocator,
        pairs: &[Pair],
        width: f64,
        pieces: &mut Vec<Piece>,
        quoter: &mut SmartQuoter,
        fr: &mut bool,
    ) -> SourceResult<()> {
        for &(child, styles) in pairs {
            if child.is::<TagElem>() {
                continue;
            } else if let Some(elem) = child.to_packed::<TextElem>() {
                let text = match styles.get(TextElem::case) {
                    Some(case) => case.apply(&elem.text).to_string(),
                    None => elem.text.to_string(),
                };
                push_text(pieces, text, run_props(styles));
            } else if child.is::<SpaceElem>() {
                push_text(pieces, " ".into(), run_props(styles));
            } else if child.is::<LinebreakElem>() {
                pieces.push(Piece::Inline(Inline::Break));
            } else if let Some(elem) = child.to_packed::<SmartQuoteElem>() {
                let quote = smart_quote(elem, styles, last_char(pieces), quoter);
                push_text(pieces, quote, run_props(styles));
            } else if let Some(elem) = child.to_packed::<HElem>() {
                match elem.amount {
                    Spacing::Fr(_) => {
                        *fr = true;
                        pieces.push(Piece::Inline(Inline::Tab { props: run_props(styles) }));
                    }
                    ref spacing => {
                        let amount = spacing_amount(spacing, styles, width);
                        if amount.abs() > f64::EPSILON {
                            let space = line_metrics(self.engine.world, styles).space;
                            pieces.push(Piece::Space(amount, run_props(styles), space));
                        }
                    }
                }
            } else if let Some(elem) = child.to_packed::<BoxElem>() {
                self.inline_box(locator, child, elem, styles, width, pieces, quoter, fr)?;
            } else {
                self.inline_fallback(locator, child, styles, width, pieces)?;
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn inline_box(
        &mut self,
        locator: &mut SplitLocator,
        child: &Content,
        elem: &typst::foundations::Packed<BoxElem>,
        styles: StyleChain,
        width: f64,
        pieces: &mut Vec<Piece>,
        quoter: &mut SmartQuoter,
        fr: &mut bool,
    ) -> SourceResult<()> {
        let fixed = match elem.width.get(styles) {
            Sizing::Rel(rel) => Some(rel.abs.resolve(styles).to_pt() + rel.rel.get() * width),
            _ => None,
        };
        let Some(body) = elem.body.get_ref(styles) else {
            if let Some(amount) = fixed {
                let space = line_metrics(self.engine.world, styles).space;
                pieces.push(Piece::Space(amount, run_props(styles), space));
            }
            return Ok(());
        };
        let arenas = Arenas::default();
        let (inner, kind) = self.realize_fragment(locator, &arenas, body, styles)?;
        let empty = inner.iter().all(|(content, _)| content.is::<TagElem>());
        if kind != FragmentKind::Inline && !empty {
            return self.inline_fallback(locator, child, styles, width, pieces);
        }
        self.collect(locator, &inner, width, pieces, quoter, fr)?;
        // A fixed-width box (e.g. a tab cell) is padded out to its width:
        // the rest of the box after its content becomes sized space.
        if let Some(amount) = fixed {
            let natural = self.natural_width(body, styles)?;
            let rest = amount - natural;
            if rest.abs() > MIN_BOX_REST {
                let space = line_metrics(self.engine.world, styles).space;
                pieces.push(Piece::Space(rest, run_props(styles), space));
            }
        }
        Ok(())
    }

    /// The width of inline content laid out on one line, measured with a
    /// throwaway locator so the real one is untouched.
    fn natural_width(&mut self, body: &Content, styles: StyleChain) -> SourceResult<f64> {
        let mut probe = Locator::root().split();
        let frame = self.layout_with_paged_rules(&mut probe, body, styles, 0.0, true)?;
        Ok(frame.width().to_pt())
    }

    fn inline_fallback(
        &mut self,
        locator: &mut SplitLocator,
        child: &Content,
        styles: StyleChain,
        width: f64,
        pieces: &mut Vec<Piece>,
    ) -> SourceResult<()> {
        if let Some(picture) = self.render_picture(locator, child, styles, width, true)? {
            pieces.push(Piece::Inline(Inline::Picture(picture)));
        }
        Ok(())
    }
}

fn push_text(pieces: &mut Vec<Piece>, text: String, props: RunProps) {
    if let Some(Piece::Inline(Inline::Text { text: prev, props: prev_props })) = pieces.last_mut()
        && *prev_props == props
    {
        prev.push_str(&text);
        return;
    }
    pieces.push(Piece::Inline(Inline::Text { text, props }));
}

fn last_char(pieces: &[Piece]) -> Option<char> {
    pieces.iter().rev().find_map(|piece| match piece {
        Piece::Inline(Inline::Text { text, .. }) => text.chars().last(),
        Piece::Space(..) => Some(' '),
        _ => None,
    })
}

fn smart_quote(
    elem: &SmartQuoteElem,
    styles: StyleChain,
    before: Option<char>,
    quoter: &mut SmartQuoter,
) -> String {
    let double = elem.double.get(styles);
    if !elem.enabled.get(styles) {
        return SmartQuotes::fallback(double).to_string();
    }
    let quotes = SmartQuotes::get(
        elem.quotes.get_ref(styles),
        styles.get(TextElem::lang),
        styles.get(TextElem::region),
        elem.alternative.get(styles),
    );
    quoter.quote(before, &quotes, double).to_string()
}

/// Resolves horizontal spacing pieces. Trailing spacing (and the spaces just
/// before it) is reported separately; everything else becomes a space run
/// whose character spacing makes it exactly as wide as Typst's spacing.
fn finish(mut pieces: Vec<Piece>, fr: bool) -> InlineOut {
    let mut trailing = 0.0;
    loop {
        match pieces.last() {
            // Typst ignores a line break at the very end of a paragraph.
            Some(Piece::Inline(Inline::Break)) => {
                pieces.pop();
            }
            Some(Piece::Space(amount, ..)) => {
                trailing += amount;
                pieces.pop();
                trailing += strip_trailing_spaces(&mut pieces);
            }
            _ => break,
        }
    }
    let inlines = pieces
        .into_iter()
        .map(|piece| match piece {
            Piece::Inline(inline) => inline,
            Piece::Space(amount, mut props, space) => {
                props.spacing = Some(amount - space);
                Inline::Text { text: " ".into(), props }
            }
        })
        .collect();
    InlineOut { inlines, trailing, fr }
}

/// Removes trailing ASCII spaces from the last text run, returning their
/// approximate width (0.25em each).
fn strip_trailing_spaces(pieces: &mut Vec<Piece>) -> f64 {
    let Some(Piece::Inline(Inline::Text { text, props })) = pieces.last_mut() else {
        return 0.0;
    };
    let trimmed = text.trim_end_matches(' ');
    let count = text.len() - trimmed.len();
    let width = count as f64 * 0.25 * props.size.unwrap_or(11.0);
    text.truncate(trimmed.len());
    if text.is_empty() {
        pieces.pop();
    }
    width
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(t: &str) -> Piece {
        Piece::Inline(Inline::Text { text: t.into(), props: RunProps { size: Some(12.0), ..Default::default() } })
    }

    #[test]
    fn trailing_spacing_moves_out_with_preceding_space() {
        let out = finish(vec![text("Plaintiff(s), "), Piece::Space(24.0, RunProps::default(), 3.0)], false);
        assert!((out.trailing - 27.0).abs() < 1e-9);
        match &out.inlines[..] {
            [Inline::Text { text, .. }] => assert_eq!(text, "Plaintiff(s),"),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn leading_spacing_becomes_spaced_run() {
        let out = finish(vec![Piece::Space(12.0, RunProps::default(), 3.0), text("vs.")], false);
        assert_eq!(out.trailing, 0.0);
        match &out.inlines[0] {
            Inline::Text { text, props } => {
                assert_eq!(text, " ");
                assert_eq!(props.spacing, Some(9.0));
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}
