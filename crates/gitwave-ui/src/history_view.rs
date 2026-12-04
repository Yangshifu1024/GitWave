use std::fmt::Write;

use gitwave_core::domain::diff::{DiffLineKind, FileDiff};
use gitwave_core::domain::history::{CommitRefKind, CommitSummary, FileSummary};
use gitwave_core::domain::history_graph::RowArt;
use gitwave_core::infrastructure::{git::diff_preview::DiffPreview, history_time};
use nsh_base::{DiffInline, DiffLayout, DiffViewElement, TreeItem, diff_view};
use nsh_core::prelude::*;

pub(crate) fn files_tree(files: &[FileSummary]) -> Vec<TreeItem> {
    let mut roots = Vec::new();
    for file in files {
        let mut path = file.path.as_str();
        let mut prefix = String::new();
        let mut nodes = &mut roots;
        while let Some((segment, rest)) = path.split_once('/') {
            prefix.push_str(segment);
            prefix.push('/');
            let index = match nodes
                .iter()
                .position(|item: &TreeItem| item.id.as_ref() == prefix.as_str())
            {
                Some(index) => index,
                None => {
                    nodes.push(TreeItem::new(prefix.clone(), segment.to_owned()));
                    nodes.len() - 1
                }
            };
            nodes = &mut nodes[index].children;
            path = rest;
        }
        nodes.push(TreeItem::new(file.path.clone(), path.to_owned()));
    }
    sort_tree(&mut roots);
    roots
}

fn sort_tree(items: &mut [TreeItem]) {
    items.sort_by(|left, right| {
        left.children
            .is_empty()
            .cmp(&right.children.is_empty())
            .then_with(|| left.label.as_ref().cmp(right.label.as_ref()))
    });
    for item in items {
        sort_tree(&mut item.children);
    }
}

pub(crate) fn first_file(items: &[TreeItem]) -> Option<SharedString> {
    let mut item = items.first()?;
    while let Some(child) = item.children.first() {
        item = child;
    }
    Some(item.id.clone())
}

pub(crate) fn patch(preview: &DiffPreview) -> SharedString {
    let mut patch = String::new();
    for file in &preview.diff.files {
        append_file_patch(file, &mut patch);
    }
    patch.into()
}

fn append_file_patch(file: &FileDiff, patch: &mut String) {
    for hunk in &file.hunks {
        if hunk.lines.is_empty() {
            continue;
        }
        // A bounded preview can end partway through a hunk.
        let old_lines = hunk
            .lines
            .iter()
            .filter(|line| line.kind != DiffLineKind::Added)
            .count();
        let new_lines = hunk
            .lines
            .iter()
            .filter(|line| line.kind != DiffLineKind::Removed)
            .count();
        let _ = writeln!(
            patch,
            "@@ -{},{} +{},{} @@",
            hunk.old_start, old_lines, hunk.new_start, new_lines
        );
        for line in &hunk.lines {
            let prefix = match line.kind {
                DiffLineKind::Added => '+',
                DiffLineKind::Removed => '-',
                DiffLineKind::Context => ' ',
            };
            patch.push(prefix);
            patch.push_str(&line.content);
            patch.push('\n');
        }
    }
}

pub(crate) fn diff_panel(
    selected_file: Signal<Option<SharedString>>,
    preview: Signal<Option<DiffPreview>>,
    split: Signal<bool>,
) -> DiffViewElement {
    let patch = computed(move || preview.with(|preview| preview.as_ref().map(patch)));
    diff_view()
        .font_size(crate::appearance::code_size())
        .patch(patch)
        .layout(move || {
            if split.get() {
                DiffLayout::Split
            } else {
                DiffLayout::Unified
            }
        })
        .language(selected_file)
        .inline(DiffInline::Char)
        .flex_1()
}

pub(crate) const HISTORY_ROW_HEIGHT: f32 = 28.0;
const MID_ROW: f32 = HISTORY_ROW_HEIGHT / 2.0;
const NODE_RADIUS: f32 = 3.2;

pub(crate) fn commit_columns(
    commit: Memo<Option<CommitSummary>>,
    width: Signal<f32>,
) -> impl IntoElement {
    view()
        .flex_row()
        .flex_1()
        .min_w(px(0.0))
        .items_center()
        .gap_2()
        .child(
            text(move || {
                commit.with(|commit| {
                    commit
                        .as_ref()
                        .map(|commit| commit.message_summary.clone())
                        .unwrap_or_default()
                })
            })
            .flex_1()
            .min_w(px(0.0))
            .truncate(),
        )
        .child(dynamic(move || {
            commit.with(|commit| {
                let commit = commit.as_ref()?;
                (!commit.refs.is_empty()).then(|| {
                    let labels = commit
                        .refs
                        .iter()
                        .map(|reference| reference.name.as_str())
                        .collect::<Vec<_>>()
                        .join(" · ");
                    let glyph = if commit.refs.iter().all(|reference| reference.kind == CommitRefKind::Tag) {
                        crate::chrome::glyph::TAG
                    } else {
                        crate::chrome::glyph::BRANCH
                    };
                    view()
                        .app_class("h-4 flex-row items-center gap-1 rounded-sm bg-secondary px-1.5 text-[11px] text-secondary-foreground")
                        .max_w(px(136.0))
                        .overflow_hidden()
                        .tooltip(crate::chrome::tooltip_label(labels.clone()))
                        .child(crate::chrome::icon(glyph, 11.0))
                        .child(text(labels).min_w(px(0.0)).truncate())
                })
            })
        }))
        .child(dynamic(move || {
            (width.get() >= 512.0).then(|| {
                text(move || {
                    commit.with(|commit| {
                        commit
                            .as_ref()
                            .map(|commit| commit.sha.get(..7).unwrap_or(&commit.sha).to_owned())
                            .unwrap_or_default()
                    })
                })
                .w(px(65.0))
                .app_class("font-mono text-[11px] text-muted-foreground group-selected/history-row:text-foreground")
                .flex_none()
            })
        }))
        .child(dynamic(move || {
            (width.get() >= 672.0).then(|| {
                view()
                    .flex_row()
                    .flex_none()
                    .gap_2()
                    .child(
                        text(move || {
                            commit.with(|commit| {
                                commit
                                    .as_ref()
                                    .map(|commit| commit.author.clone())
                                    .unwrap_or_default()
                            })
                        })
                        .w(px(118.0))
                        .app_class("text-[11px] text-muted-foreground group-selected/history-row:text-foreground")
                        .truncate(),
                    )
                    .child(
                        text(move || {
                            commit.with(|commit| {
                                commit.as_ref().map_or_else(String::new, |commit| {
                                    history_time::label(
                                        commit.time,
                                        chrono::Local::now().timestamp(),
                                        nsh_core::element::locale().language() == "zh",
                                    )
                                })
                            })
                        })
                        .tabular_nums()
                        .w(px(66.0))
                        .app_class("text-[11px] text-muted-foreground group-selected/history-row:text-foreground")
                        .truncate(),
                    )
            })
        }))
}

pub(crate) fn graph_width(commits: &[CommitSummary]) -> f32 {
    commits
        .iter()
        .map(|commit| commit.lane)
        .max()
        .map_or(0.0, |lane| lane_x(lane) + 8.0)
}

pub(crate) fn graph_row(commit: &CommitSummary, row: &RowArt, head: bool, radix: bool) -> Painter {
    let dark = nsh_core::element::dark();
    let theme = nsh_base::theme();
    // Neutral needs different chart shades in each mode for contrast. The Radix
    // chart tokens already supply a contrasting color for each mode.
    let lanes: &[AdaptiveColor] = if radix {
        &[
            theme.chart_1,
            theme.chart_2,
            theme.chart_3,
            theme.chart_4,
            theme.chart_5,
        ]
    } else if dark {
        &[theme.chart_1, theme.muted_foreground, theme.foreground]
    } else {
        &[
            theme.chart_3,
            theme.chart_5,
            theme.chart_4,
            theme.foreground,
            theme.primary,
        ]
    };
    let color_for_mode = |color: AdaptiveColor| if dark { color.dark } else { color.light };
    let lane_color = |lane: u32| color_for_mode(lanes[lane as usize % lanes.len()]);
    let surface = color_for_mode(theme.background);
    let color = if head {
        color_for_mode(theme.color("accent-text").unwrap_or(theme.primary))
    } else {
        lane_color(commit.lane)
    };
    let node = lane_x(commit.lane);
    let mut painter = Painter::new().line_width(1.5);
    for &lane in &row.through {
        painter = line(
            painter.stroke_style(lane_color(lane)),
            lane_x(lane),
            0.0,
            lane_x(lane),
            HISTORY_ROW_HEIGHT,
        );
    }
    for &lane in &row.incoming {
        painter = curve(
            painter.stroke_style(lane_color(lane)),
            lane_x(lane),
            0.0,
            node,
            MID_ROW - NODE_RADIUS,
        );
    }
    if !commit.parents.is_empty() {
        painter = line(
            painter.stroke_style(color),
            node,
            MID_ROW + NODE_RADIUS,
            node,
            HISTORY_ROW_HEIGHT,
        );
    }
    for &lane in &row.outgoing {
        painter = curve(
            painter.stroke_style(color),
            node,
            MID_ROW + NODE_RADIUS,
            lane_x(lane),
            HISTORY_ROW_HEIGHT,
        );
    }
    let radius = if head { NODE_RADIUS + 1.0 } else { NODE_RADIUS };
    painter = painter
        .fill_style(color)
        .stroke_style(surface)
        .begin_path()
        .arc(node, MID_ROW, radius, 0.0, std::f32::consts::TAU)
        .fill()
        .stroke();
    if head || commit.parents.len() > 1 {
        painter = painter
            .stroke_style(color)
            .begin_path()
            .arc(node, MID_ROW, radius + 2.0, 0.0, std::f32::consts::TAU)
            .stroke();
    }
    painter
}

fn lane_x(lane: u32) -> f32 {
    16.0 + 18.0 * lane as f32
}

fn line(painter: Painter, from_x: f32, from_y: f32, to_x: f32, to_y: f32) -> Painter {
    painter
        .begin_path()
        .move_to(from_x, from_y)
        .line_to(to_x, to_y)
        .stroke()
}

fn curve(painter: Painter, from_x: f32, from_y: f32, to_x: f32, to_y: f32) -> Painter {
    let mid_y = (from_y + to_y) / 2.0;
    painter
        .begin_path()
        .move_to(from_x, from_y)
        .bezier_curve_to(
            point(px(from_x), px(mid_y)),
            point(px(to_x), px(mid_y)),
            point(px(to_x), px(to_y)),
        )
        .stroke()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitwave_core::domain::history::FileStatus;

    #[test]
    fn first_diff_is_from_the_first_directory() {
        let files =
            ["README.md", "docs/greeting.txt", "other/greeting.txt"].map(|path| FileSummary {
                path: path.to_owned(),
                old_path: None,
                kind: FileStatus::Added,
                additions: 1,
                deletions: 0,
            });
        let items = files_tree(&files);
        assert_eq!(first_file(&items).as_deref(), Some("docs/greeting.txt"));
        assert_eq!(items[0].id.as_ref(), "docs/");
    }
}
