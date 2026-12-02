//! Indexed row layout for unified and side-by-side views. The text is owned once.
use crate::{history::Repository, image_diff::ImageDiff, palette::DiffColors};
use gitwave_core::application::use_cases::{DiffPreviewRequest, get_diff_preview};
use gitwave_core::domain::{
    diff::{DiffLine, DiffLineKind},
    error::Result,
};
use gitwave_core::infrastructure::git::diff_preview::DiffPreview;
use gpui_kit::{prelude::*, *};
use std::{ops::Range, sync::Arc};

#[derive(Clone, Copy)]
enum Side {
    Left,
    Right,
}

#[derive(Clone)]
enum Row {
    Header(String),
    Lines {
        left: Option<usize>,
        right: Option<usize>,
        show: Side,
    },
}

#[derive(Default)]
pub struct Patch {
    lines: Vec<DiffLine>,
    unified: Vec<Row>,
    split: Vec<Row>,
    pub additions: u32,
    pub deletions: u32,
    pub too_large: bool,
    pub truncated: bool,
    images: Option<Entity<ImageDiff>>,
}

pub struct LoadedPatch {
    patch: Patch,
    images: Option<ImageDiff>,
}

impl LoadedPatch {
    pub async fn load(
        target: &Repository,
        request: &DiffPreviewRequest,
        previous: Option<ImageDiff>,
    ) -> Result<Self> {
        let preview = get_diff_preview(&target.core, &target.workspace, &target.repo, request)?;
        let images = match preview.diff.files.first() {
            Some(file) => {
                ImageDiff::load(
                    target,
                    file,
                    preview.selected_worktree_deleted,
                    previous.as_ref(),
                )
                .await
            }
            None => None,
        };
        let mut patch = Patch::from(preview);
        if images.is_some() {
            // The image limit is independent of the text preview limit.
            patch.truncated = false;
            patch.too_large = false;
        }
        Ok(Self { patch, images })
    }

    pub fn mount(mut self, previous: Option<&Patch>, cx: &mut App) -> Arc<Patch> {
        self.patch.images = self.images.map(|images| {
            if let Some(previous) = previous.and_then(|patch| patch.images.as_ref()) {
                previous.update(cx, |view, cx| view.replace(images, cx));
                previous.clone()
            } else {
                images.mount(cx)
            }
        });
        Arc::new(self.patch)
    }
}

impl From<DiffPreview> for Patch {
    fn from(preview: DiffPreview) -> Self {
        let mut patch = Self {
            truncated: preview.truncated,
            too_large: preview.too_large,
            ..Self::default()
        };
        for file in preview.diff.files {
            patch.additions += file.additions;
            patch.deletions += file.deletions;
            for hunk in file.hunks {
                let header = Row::Header(format!(
                    "@@ -{},{} +{},{} @@",
                    hunk.old_start, hunk.old_lines, hunk.new_start, hunk.new_lines
                ));
                patch.unified.push(header.clone());
                patch.split.push(header);
                let mut block = hunk.lines.into_iter().peekable();
                while let Some(first) = block.peek() {
                    if first.kind == DiffLineKind::Context {
                        let index = patch.lines.len();
                        patch.lines.push(block.next().unwrap());
                        let row = Row::Lines {
                            left: Some(index),
                            right: Some(index),
                            show: Side::Left,
                        };
                        patch.unified.push(row.clone());
                        patch.split.push(row);
                        continue;
                    }
                    let (mut removed, mut added) = (Vec::new(), Vec::new());
                    while let Some(line) = block.next_if(|line| line.kind != DiffLineKind::Context)
                    {
                        if line.kind == DiffLineKind::Removed {
                            removed.push(patch.lines.len());
                        } else {
                            added.push(patch.lines.len());
                        }
                        patch.lines.push(line);
                    }
                    for i in 0..added.len().max(removed.len()) {
                        patch.split.push(Row::Lines {
                            left: removed.get(i).copied(),
                            right: added.get(i).copied(),
                            show: Side::Left,
                        });
                    }
                    for (i, &left) in removed.iter().enumerate() {
                        patch.unified.push(Row::Lines {
                            left: Some(left),
                            right: added.get(i).copied(),
                            show: Side::Left,
                        });
                    }
                    for (i, &right) in added.iter().enumerate() {
                        patch.unified.push(Row::Lines {
                            left: removed.get(i).copied(),
                            right: Some(right),
                            show: Side::Right,
                        });
                    }
                }
            }
        }
        patch
    }
}

// GPUI highlight spans use UTF-8 byte offsets. Compare Unicode scalars first.
fn changed(text: &str, other: &str) -> Range<usize> {
    let prefix: usize = text
        .chars()
        .zip(other.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum();
    let suffix: usize = text[prefix..]
        .chars()
        .rev()
        .zip(other[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum();
    prefix..text.len() - suffix
}

impl Patch {
    pub fn image_snapshot(&self, cx: &App) -> Option<ImageDiff> {
        self.images.as_ref().map(|images| images.read(cx).clone())
    }

    fn cell(
        &self,
        index: Option<usize>,
        counterpart: Option<usize>,
        side: Side,
        colors: &DiffColors,
    ) -> Div {
        let line = index.map(|i| &self.lines[i]);
        let number = line.and_then(|l| match side {
            Side::Left => l.old_line_no,
            Side::Right => l.new_line_no,
        });
        let (fill, mark) = match line.map(|l| &l.kind) {
            Some(DiffLineKind::Added) => colors.added,
            Some(DiffLineKind::Removed) => colors.removed,
            _ => (colors.panel, colors.panel),
        };
        let raw = line.map_or("", |l| l.content.trim_end_matches(['\r', '\n']));
        let span = counterpart
            .filter(|_| index != counterpart)
            .map(|i| changed(raw, self.lines[i].content.trim_end_matches(['\r', '\n'])));
        let text = StyledText::new(raw.to_owned()).with_highlights(
            span.filter(|r| !r.is_empty()).into_iter().map(|r| {
                (
                    r,
                    HighlightStyle {
                        background_color: Some(rgb(mark).into()),
                        ..Default::default()
                    },
                )
            }),
        );
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .bg(rgb(fill))
            .child(
                div()
                    .w(px(48.))
                    .flex_none()
                    .pr(px(8.))
                    .text_right()
                    .bg(rgb(crate::palette::elevated()))
                    .text_color(rgb(crate::palette::text_muted()))
                    .child(number.map(|n| n.to_string()).unwrap_or_default()),
            )
            .child(div().px(px(8.)).whitespace_nowrap().child(text))
    }

    pub fn unified_rows(&self) -> usize {
        self.unified.len()
    }

    pub fn render(
        self: &Arc<Self>,
        cx: &App,
        split: bool,
        scroll: Option<&UniformListScrollHandle>,
    ) -> AnyElement {
        let patch = Arc::clone(self);
        let count = if split {
            self.split.len()
        } else {
            self.unified.len()
        };
        let list = uniform_list("diff-lines", count, move |range: Range<usize>, _, _| {
            let rows = if split { &patch.split } else { &patch.unified };
            let colors = crate::palette::diff_colors();
            range
                .map(|i| {
                    let row = div()
                        .h(px(crate::fonts::mono_px(20.)))
                        .w_full()
                        .flex()
                        .items_center()
                        .font(crate::fonts::mono())
                        .text_size(px(crate::fonts::mono_px(12.)));
                    match &rows[i] {
                        Row::Header(header) => row
                            .px_2()
                            .bg(rgb(colors.hunk_background))
                            .text_color(rgb(colors.hunk_foreground))
                            .child(header.clone()),
                        Row::Lines { left, right, show } => {
                            if split {
                                row.child(patch.cell(*left, *right, Side::Left, &colors))
                                    .child(patch.cell(*right, *left, Side::Right, &colors))
                            } else {
                                match show {
                                    Side::Left => {
                                        row.child(patch.cell(*left, *right, *show, &colors))
                                    }
                                    Side::Right => {
                                        row.child(patch.cell(*right, *left, *show, &colors))
                                    }
                                }
                            }
                        }
                    }
                })
                .collect()
        })
        .size_full();
        let Some(scroll) = scroll else {
            return list.into_any_element();
        };
        div()
            .size_full()
            .relative()
            .child(list.track_scroll(scroll))
            .child(crate::ui::vertical_scrollbar(
                cx,
                "history-diff-scrollbar",
                scroll,
            ))
            .into_any_element()
    }
}

type BlameClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[allow(clippy::too_many_arguments)]
pub fn viewer(
    cx: &App,
    preview: &Arc<Patch>,
    path: String,
    staged: Option<bool>,
    split: bool,
    toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_blame: Option<BlameClick>,
    scroll: Option<&UniformListScrollHandle>,
) -> AnyElement {
    viewer_with_notice(
        cx, preview, path, staged, split, toggle, on_blame, None, scroll,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn viewer_with_notice(
    cx: &App,
    preview: &Arc<Patch>,
    path: String,
    staged: Option<bool>,
    split: bool,
    toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_blame: Option<BlameClick>,
    notice: Option<AnyElement>,
    scroll: Option<&UniformListScrollHandle>,
) -> AnyElement {
    use crate::history::icon;
    let custom_notice = notice.is_some();
    let toolbar = div()
        .h(px(40.))
        .flex_none()
        .px_3()
        .flex()
        .items_center()
        .gap_2()
        .border_b_1()
        .border_color(rgb(crate::palette::border()))
        .bg(rgb(crate::palette::elevated()))
        .child(div().min_w_0().flex_1().truncate().child(path))
        .when_some(staged, |bar, staged| {
            bar.child(
                div()
                    .text_size(px(10.))
                    .child(if staged { "STAGED" } else { "UNSTAGED" }),
            )
        })
        .child(
            div()
                // Web `text-success`. Light success stays #17c964.
                .text_color(rgb(0x17c964))
                .child(format!("+{}", preview.additions)),
        )
        .child(
            div()
                // Web `text-danger`. Light danger stays #ff383c.
                .text_color(rgb(0xff383c))
                .child(format!("-{}", preview.deletions)),
        )
        .children(on_blame.map(crate::blame::button))
        .child(
            div()
                .id("diff-mode")
                .focusable()
                .tab_stop(true)
                .focus_visible(|d| d.border_1().border_color(rgb(crate::palette::accent())))
                .role(Role::Button)
                .aria_label(if split { "Unified view" } else { "Split view" })
                .p_1()
                .child(icon(if split { "square" } else { "columns-2" }, 14.))
                .on_click(toggle),
        );
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(toolbar)
        .when(!custom_notice && preview.too_large, |d| {
            d.child("File too large to preview")
        })
        .when(!custom_notice && preview.truncated, |d| {
            d.child("Diff truncated")
        })
        .children(notice)
        .child(div().flex_1().min_h_0().child(match &preview.images {
            Some(images) => images.clone().into_any_element(),
            None => preview.render(cx, split, scroll),
        }))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::changed;
    #[test]
    fn highlights_are_byte_aligned_for_cjk_and_non_bmp_text() {
        let a = "Hello · 你好 🌊";
        let b = "Hello · 您好 🌊";
        assert_eq!(&a[changed(a, b)], "你");
        assert_eq!(&b[changed(b, a)], "您");
        assert_eq!(changed("🌊", "🌊波"), 4..4);
    }
}
