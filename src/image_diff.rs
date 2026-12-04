//! Decode the selected Git blobs into native image panes.
use crate::{history::Repository, locale::diff_image as text};
use gitwave_core::infrastructure::git::image_preview::ImageFormat as Format;
use gitwave_core::{
    application::use_cases::get_image_bytes_at,
    domain::{diff::FileDiff, error_codes::usecases::IMAGE_TOO_LARGE},
};
use gpui_kit::{prelude::*, *};
use std::sync::Arc;

static IMAGE_DECODER: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

fn render_image(format: Format, bytes: &[u8]) -> anyhow::Result<RenderImage> {
    let mut frames = format.decode(bytes)?;
    // GPUI textures use BGRA.
    for frame in &mut frames {
        for pixel in frame.buffer_mut().as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
    }
    Ok(RenderImage::new(frames))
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
            let pane = match render_image(format, &bytes) {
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
    use super::{Format, render_image};
    use std::io::Cursor;

    #[test]
    fn gpui_preview_uses_bgra_pixel_order() {
        let mut png = Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(2, 1, image::Rgba([12, 74, 194, 255]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let format = Format::from_path("asset.PNG").unwrap();
        let decoded = render_image(format, png.get_ref()).unwrap();
        assert_eq!(&decoded.as_bytes(0).unwrap()[..4], &[194, 74, 12, 255]);
    }
}
