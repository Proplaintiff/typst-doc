//! Fallback for content without a Word equivalent: lay it out with Typst and
//! embed the result as a picture, so nothing silently disappears.

use comemo::TrackedMut;
use typst::diag::SourceResult;
use typst::engine::{Engine, Route};
use typst::foundations::{Content, NativeElement, Smart, StyleChain};
use typst::introspection::SplitLocator;
use typst::layout::{Abs, Axes, Frame, Region, Sides, Size};
use typst_layout::Page;
use typst_render::RenderOptions;

use super::Converter;
use super::flow::Elem;
use crate::model::{Block, Inline, Media, ParProps, Paragraph, Picture};

/// Rendering resolution for fallback pictures (pixels per point).
const PIXELS_PER_PT: f64 = 4.0;

impl Converter<'_, '_> {
    /// Renders content to a PNG picture sized like Typst's layout of it.
    pub fn render_picture(
        &mut self,
        locator: &mut SplitLocator,
        content: &Content,
        styles: StyleChain,
        width: f64,
        inline: bool,
    ) -> SourceResult<Option<Picture>> {
        let frame = self.layout_with_paged_rules(locator, content, styles, width, inline)?;
        if frame.width() <= Abs::zero() || frame.height() <= Abs::zero() {
            return Ok(None);
        }
        self.warn(
            content.span(),
            &format!("{} has no Word equivalent and was embedded as an image", content.elem().name()),
        );
        Ok(Some(self.embed_frame(frame)))
    }

    /// Embeds a laid-out frame as a PNG picture.
    pub fn embed_frame(&mut self, frame: Frame) -> Picture {
        let (width, height) = (frame.width().to_pt(), frame.height().to_pt());
        let page = Page {
            frame,
            bleed: Sides::splat(Abs::zero()),
            fill: Smart::Custom(None),
            numbering: None,
            supplement: Content::empty(),
            number: 1,
        };
        let options = RenderOptions {
            pixel_per_pt: typst::utils::Scalar::new(PIXELS_PER_PT),
            ..Default::default()
        };
        let pixmap = typst_render::render(&page, &options);
        let data = pixmap.encode_png().unwrap_or_default();
        // Identical images (e.g. the same header on every page) share media.
        let media = match self.media.iter().position(|m| m.data == data) {
            Some(index) => index,
            None => {
                self.media.push(Media { data, ext: "png" });
                self.media.len() - 1
            }
        };
        Picture { media, width, height }
    }

    /// A block-level fallback: the picture in its own paragraph.
    pub fn fallback_block(
        &mut self,
        locator: &mut SplitLocator,
        content: &Content,
        styles: StyleChain,
        width: f64,
    ) -> SourceResult<Elem> {
        let Some(picture) = self.render_picture(locator, content, styles, width, false)? else {
            return Ok(Elem::exact(vec![]));
        };
        let props = ParProps {
            align: super::block::block_align(styles),
            line_exact: Some(picture.height),
            ..Default::default()
        };
        let par = Paragraph { props, inlines: vec![Inline::Picture(picture)] };
        Ok(Elem::exact(vec![Block::Paragraph(par)]))
    }

    /// Lays content out with the standard (paged) rules. The DOCX library
    /// cannot be used for layout because its replaced rules would recurse.
    pub(super) fn layout_with_paged_rules(
        &mut self,
        locator: &mut SplitLocator,
        content: &Content,
        styles: StyleChain,
        width: f64,
        inline: bool,
    ) -> SourceResult<Frame> {
        let library = self.paged_library;
        let engine = &mut *self.engine;
        let mut paged = Engine {
            library,
            world: engine.world,
            introspector: engine.introspector,
            traced: engine.traced,
            sink: TrackedMut::reborrow_mut(&mut engine.sink),
            route: Route::extend(engine.route.track()),
        };
        let base = if inline { Abs::inf() } else { Abs::pt(width) };
        let region = Region::new(Size::new(base, Abs::inf()), Axes::splat(false));
        let content = if inline {
            typst::layout::BoxElem::new()
                .with_body(Some(content.clone()))
                .pack()
        } else {
            content.clone()
        };
        let locator = locator.next(&content.span());
        (library.routines.layout_frame)(&mut paged, &content, locator, styles, region)
    }
}
