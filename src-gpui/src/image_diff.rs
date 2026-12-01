//! Decode the selected Git blobs into native image panes.
use crate::{history::Repository, locale::diff_image as text};
use gitwave_core::{
    application::use_cases::get_image_bytes_at,
    domain::{diff::FileDiff, error_codes::usecases::IMAGE_TOO_LARGE},
};
use gpui_kit::{prelude::*, *};
use image::{AnimationDecoder, DynamicImage, Frame, ImageDecoder, ImageReader};
use resvg::{tiny_skia, usvg};
use std::{
    io::Cursor,
    sync::{Arc, Mutex, OnceLock},
};

// Bound allocations even for highly compressed or animated input.
const MAX_DIMENSION: u32 = 8192;
const MAX_DECODED_BYTES: usize = 128 * 1024 * 1024;
const MAX_FRAMES: usize = 2_000;
const MAX_SVG_DIMENSION: u32 = 1024;
const MAX_SVG_DEPTH: usize = 64;
static IMAGE_DECODER: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

#[derive(Clone, Copy)]
enum Format {
    Raster(image::ImageFormat),
    Svg,
}

impl Format {
    fn from_path(path: &str) -> Option<Self> {
        let (stem, extension) = path.rsplit_once('.')?;
        if stem.is_empty() {
            return None;
        }
        use image::ImageFormat::*;
        Some(Self::Raster(
            match extension.to_ascii_lowercase().as_str() {
                "png" => Png,
                "jpg" | "jpeg" => Jpeg,
                "gif" => Gif,
                "webp" => WebP,
                "bmp" => Bmp,
                "ico" => Ico,
                "svg" => return Some(Self::Svg),
                _ => return None,
            },
        ))
    }

    fn decode(self, bytes: &[u8]) -> anyhow::Result<RenderImage> {
        let mut frames = match self {
            Self::Raster(format) => decode_raster(bytes, format)?,
            Self::Svg => vec![decode_svg(bytes)?],
        };
        for frame in &mut frames {
            // GPUI textures use BGRA.
            for pixel in frame.buffer_mut().as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
        }
        Ok(RenderImage::new(frames))
    }
}

fn raster_limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(MAX_DECODED_BYTES as u64);
    limits
}

fn raster_reader(bytes: &[u8], format: image::ImageFormat) -> ImageReader<Cursor<&[u8]>> {
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(raster_limits());
    reader
}

fn frame_limit(decoder: &impl ImageDecoder) -> anyhow::Result<usize> {
    let (width, height) = decoder.dimensions();
    let bytes = u64::from(width) * u64::from(height) * 4;
    anyhow::ensure!((1..=MAX_DECODED_BYTES as u64).contains(&bytes));
    Ok(MAX_FRAMES.min(MAX_DECODED_BYTES / bytes as usize))
}

fn decode_raster(bytes: &[u8], format: image::ImageFormat) -> anyhow::Result<Vec<Frame>> {
    let frames = match format {
        image::ImageFormat::Gif => {
            let mut decoder = image::codecs::gif::GifDecoder::new(Cursor::new(bytes))?;
            decoder.set_limits(raster_limits())?;
            Some((frame_limit(&decoder)?, decoder.into_frames()))
        }
        image::ImageFormat::WebP => {
            let mut decoder = image::codecs::webp::WebPDecoder::new(Cursor::new(bytes))?;
            decoder.set_limits(raster_limits())?;
            if decoder.has_animation() {
                decoder.set_background_color(image::Rgba([0, 0, 0, 0]))?;
                Some((frame_limit(&decoder)?, decoder.into_frames()))
            } else {
                None
            }
        }
        image::ImageFormat::Png => {
            let decoder =
                image::codecs::png::PngDecoder::with_limits(Cursor::new(bytes), raster_limits())?;
            if decoder.is_apng()? {
                Some((frame_limit(&decoder)?, decoder.apng()?.into_frames()))
            } else {
                None
            }
        }
        _ => None,
    };
    if let Some((max_frames, frames)) = frames {
        let mut total = 0;
        let mut decoded = Vec::new();
        for frame in frames.take(max_frames) {
            let frame = frame?;
            total += frame.buffer().len();
            anyhow::ensure!(
                total <= MAX_DECODED_BYTES,
                "image frames exceed preview limit"
            );
            decoded.push(frame);
        }
        anyhow::ensure!(!decoded.is_empty(), "image has no frames");
        return Ok(decoded);
    }
    let mut decoder = raster_reader(bytes, format).into_decoder()?;
    let (width, height) = decoder.dimensions();
    anyhow::ensure!(
        u64::from(width) * u64::from(height) * 4 <= MAX_DECODED_BYTES as u64
            && decoder.total_bytes() <= MAX_DECODED_BYTES as u64
    );
    let orientation = decoder.orientation()?;
    let mut decoded = DynamicImage::from_decoder(decoder)?;
    decoded.apply_orientation(orientation);
    Ok(vec![Frame::new(decoded.into_rgba8())])
}

fn svg_layers(group: &usvg::Group, depth: usize) -> anyhow::Result<usize> {
    anyhow::ensure!(
        depth < MAX_SVG_DEPTH,
        "SVG group nesting exceeds preview limit"
    );
    anyhow::ensure!(
        group.clip_path().is_none() && group.mask().is_none() && group.filters().is_empty()
    );
    let mut layers = usize::from(group.should_isolate());
    for node in group.children() {
        let child = match node {
            usvg::Node::Group(group) => group,
            usvg::Node::Text(text) => text.flattened(),
            _ => continue,
        };
        layers += svg_layers(child, depth + 1)?;
    }
    Ok(layers)
}

fn decode_svg(bytes: &[u8]) -> anyhow::Result<Frame> {
    use usvg::roxmltree::{Document, ParsingOptions};

    // Parse text with DTDs disabled and bound the XML tree before conversion.
    let document = Document::parse_with_options(
        std::str::from_utf8(bytes)?,
        ParsingOptions {
            nodes_limit: 32_768,
            ..Default::default()
        },
    )?;
    for node in document.descendants().filter(|node| node.is_element()) {
        anyhow::ensure!(node.ancestors().take(MAX_SVG_DEPTH + 1).count() <= MAX_SVG_DEPTH);
        let tag = node.tag_name().name();
        // Keep recursive resource references (such as masks and <use>)
        // out of usvg conversion. Filters and patterns allocate separately.
        anyhow::ensure!(matches!(
            tag,
            "svg"
                | "g"
                | "defs"
                | "title"
                | "desc"
                | "path"
                | "rect"
                | "circle"
                | "ellipse"
                | "line"
                | "polyline"
                | "polygon"
                | "text"
                | "tspan"
                | "linearGradient"
                | "radialGradient"
                | "stop"
                | "image"
        ));
        anyhow::ensure!(tag != "svg" || node == document.root_element());
        anyhow::ensure!(
            tag == "image"
                || !node
                    .attributes()
                    .any(|attribute| attribute.name() == "href")
        );
    }
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    let embedded_budget = Mutex::new(MAX_DECODED_BYTES);
    let options = usvg::Options {
        fontdb: FONTS
            .get_or_init(|| {
                let mut fonts = usvg::fontdb::Database::new();
                fonts.load_system_fonts();
                Arc::new(fonts)
            })
            .clone(),
        image_href_resolver: usvg::ImageHrefResolver {
            // Like a browser image, a repository SVG may embed image data but
            // cannot open other files or URLs on the reader's machine.
            resolve_string: Box::new(|_, _| None),
            resolve_data: Box::new(move |_, data, _| {
                // resvg decodes these separately from the SVG pixmap. Check
                // the cumulative pixel budget before handing it any image.
                let format = image::guess_format(&data).ok()?;
                let decoder = raster_reader(&data, format).into_decoder().ok()?;
                let (width, height) = decoder.dimensions();
                let size = u64::from(width) * u64::from(height) * 4;
                let decoded_bytes = usize::try_from(size.max(decoder.total_bytes())).ok()?;
                let mut remaining = embedded_budget.lock().ok()?;
                *remaining = remaining.checked_sub(decoded_bytes)?;
                drop(decoder);
                match format {
                    image::ImageFormat::Jpeg => Some(usvg::ImageKind::JPEG(data)),
                    image::ImageFormat::Png => Some(usvg::ImageKind::PNG(data)),
                    image::ImageFormat::Gif => Some(usvg::ImageKind::GIF(data)),
                    image::ImageFormat::WebP => Some(usvg::ImageKind::WEBP(data)),
                    _ => None,
                }
            }),
        },
        ..Default::default()
    };
    let tree = usvg::Tree::from_xmltree(&document, &options)?;
    let size = tree.size();
    // resvg clips intermediate layers to a region five times the canvas
    // width and height. Downsample when needed to bound overall allocations.
    let layers = 1 + 25 * svg_layers(tree.root(), 0)?;
    let max_pixels = (MAX_DECODED_BYTES / 4 / layers) as f32;
    let budget_scale = (max_pixels / size.width() / size.height()).sqrt();
    let scale = budget_scale
        .min(MAX_SVG_DIMENSION as f32 / size.width().max(size.height()))
        .min(1.);
    let width = (size.width() * scale).floor().max(1.) as u32;
    let height = (size.height() * scale).floor().max(1.) as u32;
    anyhow::ensure!(width as usize * height as usize * 4 * layers <= MAX_DECODED_BYTES);
    let scale = scale
        .min(width as f32 / size.width())
        .min(height as f32 / size.height());
    let mut pixmap = tiny_skia::Pixmap::new(width, height)
        .ok_or_else(|| anyhow::anyhow!("invalid SVG dimensions"))?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let mut pixels = pixmap.take();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        if alpha > 0 && alpha < 255 {
            for channel in &mut pixel[..3] {
                *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha) as u8;
            }
        }
    }
    let buffer = image::RgbaImage::from_raw(width, height, pixels).expect("RGBA SVG buffer");
    Ok(Frame::new(buffer))
}

#[derive(Clone)]
enum Pane {
    Missing,
    TooLarge,
    Unreadable,
    Image(Arc<RenderImage>),
}

enum Source<'a> {
    Absent,
    Blob(&'a str),
    Worktree,
}

#[derive(Clone)]
enum VersionKey {
    Blob(String),
    Worktree(Arc<Vec<u8>>),
}

#[derive(Clone)]
struct Version {
    key: Option<VersionKey>,
    pane: Pane,
}

impl Version {
    fn with_pane(pane: Pane) -> Self {
        Self { key: None, pane }
    }
}

#[derive(Clone)]
pub(super) struct ImageDiff {
    old: Version,
    new: Version,
}

pub(super) fn is_image_path(path: &str) -> bool {
    Format::from_path(path).is_some()
}

impl ImageDiff {
    pub(super) async fn load(
        target: &Repository,
        file: &FileDiff,
        worktree_deleted: bool,
        previous: Option<&Self>,
    ) -> Option<Self> {
        let format = Format::from_path(&file.path)?;
        let _permit = IMAGE_DECODER
            .acquire()
            .await
            .expect("image decoder stays open");
        let path = &file.path;
        let repo = gitwave_core::application::use_cases::selected_repo_path(
            &target.core,
            &target.workspace,
            &target.repo,
        );
        let version = |source: Source<'_>, previous: Option<&Version>| {
            let oid = match source {
                Source::Absent => return Version::with_pane(Pane::Missing),
                Source::Worktree => None,
                Source::Blob(oid) => {
                    if let Some(prior) = previous
                        && matches!(&prior.key, Some(VersionKey::Blob(key)) if key == oid)
                    {
                        return prior.clone();
                    }
                    Some(oid)
                }
            };
            let Ok(repo) = &repo else {
                return Version::with_pane(Pane::Unreadable);
            };
            let bytes = match get_image_bytes_at(&target.core, repo, path, oid) {
                Ok(bytes) => bytes,
                Err(error) if error.code() == IMAGE_TOO_LARGE => {
                    return Version::with_pane(Pane::TooLarge);
                }
                Err(_) => return Version::with_pane(Pane::Unreadable),
            };
            if oid.is_none()
                && let Some(prior) = previous
                && matches!(&prior.key, Some(VersionKey::Worktree(key)) if **key == bytes)
            {
                return prior.clone();
            }
            let pane = match format.decode(&bytes) {
                Ok(image) => Pane::Image(Arc::new(image)),
                Err(_) => Pane::Unreadable,
            };
            let key = match oid {
                Some(oid) => VersionKey::Blob(oid.to_owned()),
                None => VersionKey::Worktree(Arc::new(bytes)),
            };
            Version {
                key: Some(key),
                pane,
            }
        };
        let old = file.old_sha.as_deref().map_or(Source::Absent, Source::Blob);
        let new = if file.staged == Some(false) {
            // libgit2 can report an OID here that was never written to the ODB.
            if worktree_deleted {
                Source::Absent
            } else {
                Source::Worktree
            }
        } else {
            file.new_sha.as_deref().map_or(Source::Absent, Source::Blob)
        };
        Some(Self {
            old: version(old, previous.map(|diff| &diff.old)),
            new: version(new, previous.map(|diff| &diff.new)),
        })
    }

    pub(super) fn replace(&mut self, next: Self, cx: &mut Context<Self>) {
        for (previous, next) in [(&self.old, &next.old), (&self.new, &next.new)] {
            if let Pane::Image(image) = &previous.pane
                && !matches!(&next.pane, Pane::Image(next) if Arc::ptr_eq(image, next))
            {
                cx.drop_image(image.clone(), None);
            }
        }
        *self = next;
        cx.notify();
    }

    pub(super) fn mount(self, cx: &mut App) -> Entity<Self> {
        cx.new(|cx: &mut Context<Self>| {
            cx.on_release(|diff, cx| {
                for pane in [&diff.old, &diff.new] {
                    if let Pane::Image(image) = &pane.pane {
                        cx.drop_image(image.clone(), None);
                    }
                }
            })
            .detach();
            self
        })
    }
}

fn pane(id: &'static str, missing: &'static str, value: &Pane) -> Div {
    let label = text(id);
    let body = match value {
        Pane::Image(image) => img(image.clone())
            .id("asset")
            .min_w_0()
            .max_w_full()
            .max_h(px(420.))
            .object_fit(ObjectFit::ScaleDown)
            .into_any_element(),
        Pane::Missing => div()
            .bg(rgb(crate::palette::elevated()))
            .px_2()
            .child(text(missing))
            .into_any_element(),
        Pane::TooLarge => text("tooLarge").into_any_element(),
        Pane::Unreadable => text("cannotDisplay").into_any_element(),
    };
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(
            div()
                .px_3()
                .py_1p5()
                .text_size(px(11.))
                .child(label.to_uppercase()),
        )
        .child(
            div()
                .id(id)
                .when(matches!(value, Pane::Image(_)), |pane| {
                    pane.role(Role::Image).aria_label(label)
                })
                .min_h(px(140.))
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .p_3()
                .text_size(px(12.))
                .text_center()
                .child(body),
        )
}

impl Render for ImageDiff {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let side_by_side =
            !matches!(self.old.pane, Pane::Missing) && !matches!(self.new.pane, Pane::Missing);
        let old = pane("old", "added", &self.old.pane);
        let new = pane("new", "deleted", &self.new.pane).when(side_by_side, |pane| {
            pane.border_l_1()
                .border_color(rgb(crate::palette::border()))
        });
        let scroll = window
            .use_keyed_state("image-diff-scroll", cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .id("image-diff")
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .size_full()
                    .child(
                        div()
                            .flex()
                            .text_color(rgb(0x68686d))
                            .border_b_1()
                            .border_color(rgb(crate::palette::border()))
                            .when(!side_by_side, |d| d.flex_col())
                            .child(old)
                            .child(new),
                    ),
            )
            .child(crate::ui::vertical_scrollbar(
                cx,
                "image-diff-scrollbar",
                &scroll,
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::Format;
    use std::io::Cursor;

    #[test]
    fn native_preview_decodes_image_bytes_and_rejects_a_pointer_file() {
        let mut png = Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(2, 1, image::Rgba([12, 74, 194, 255]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let format = Format::from_path("asset.PNG").unwrap();
        let decoded = format.decode(png.get_ref()).unwrap();
        assert_eq!(&decoded.as_bytes(0).unwrap()[..4], &[194, 74, 12, 255]);
        assert!(
            format
                .decode(b"version https://git-lfs.github.com/spec/v1")
                .is_err()
        );
    }

    #[test]
    fn svg_previews_do_not_resolve_other_local_images() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("unrelated.png");
        image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255]))
            .save(&other)
            .unwrap();
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="4" height="2">
               <rect width="2" height="2" fill="blue" />
               <image x="2" width="2" height="2" xlink:href="{}" />
               </svg>"#,
            other.display(),
        );
        let decoded = Format::Svg.decode(svg.as_bytes()).unwrap();
        let bytes = decoded.as_bytes(0).unwrap();
        assert_eq!(&bytes[..4], &[255, 0, 0, 255]);
        assert_eq!(&bytes[8..12], &[0, 0, 0, 0]);
    }

    #[test]
    fn svg_recursive_resources_and_filters_fail_before_rasterization() {
        let svg = |body| {
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024">{body}</svg>"#
            )
        };
        let filtered = svg(
            r#"<filter id="blur"><feGaussianBlur stdDeviation="2" /></filter>
           <rect width="100" height="100" filter="url(#blur)" />"#,
        );
        assert!(Format::Svg.decode(filtered.as_bytes()).is_err());
        let clipped = svg(
            r#"<clipPath id="clip"><rect width="10" height="10" /></clipPath>
           <rect width="100" height="100" clip-path="url(#clip)" />"#,
        );
        assert!(Format::Svg.decode(clipped.as_bytes()).is_err());
    }
}
