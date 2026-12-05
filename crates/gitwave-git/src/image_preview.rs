//! Bounded decoding of image previews read from a repository.

use std::{
    io::Cursor,
    sync::{Arc, Mutex, OnceLock},
};

use image::{AnimationDecoder, DynamicImage, Frame, ImageDecoder, ImageReader};
use resvg::{tiny_skia, usvg};

// Bound allocations even for highly compressed or animated input.
const MAX_DIMENSION: u32 = 8192;
const MAX_DECODED_BYTES: usize = 128 * 1024 * 1024;
const MAX_FRAMES: usize = 2_000;
const MAX_SVG_DIMENSION: u32 = 1024;
const MAX_SVG_DEPTH: usize = 64;
#[derive(Clone, Copy)]
pub enum ImageFormat {
    Raster(image::ImageFormat),
    Svg,
}

impl ImageFormat {
    pub fn from_path(path: &str) -> Option<Self> {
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

    /// Decode bounded, straight RGBA frames for a desktop preview.
    pub fn decode(self, bytes: &[u8]) -> anyhow::Result<Vec<Frame>> {
        match self {
            Self::Raster(format) => decode_raster(bytes, format),
            Self::Svg => Ok(vec![decode_svg(bytes)?]),
        }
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

#[cfg(test)]
mod tests {
    use super::ImageFormat as Format;
    use std::io::Cursor;

    #[test]
    fn decoder_preserves_rgba_and_rejects_a_pointer_file() {
        let mut png = Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(2, 1, image::Rgba([12, 74, 194, 255]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let format = Format::from_path("asset.PNG").unwrap();
        let decoded = format.decode(png.get_ref()).unwrap();
        assert_eq!(&decoded[0].buffer().as_raw()[..4], &[12, 74, 194, 255]);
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
        let bytes = decoded[0].buffer().as_raw();
        assert_eq!(&bytes[..4], &[0, 0, 255, 255]);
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
