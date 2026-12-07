use std::{collections::HashMap, fmt::Write};

use gitwave_core::application::desktop_services::{DiffPreview, history_time_label};
use gitwave_core::domain::diff::{DiffLineKind, FileDiff};
use gitwave_core::domain::history::{CommitRefKind, CommitSummary, FileStatus, FileSummary};
use gitwave_core::domain::history_graph::RowArt;
use nsh_base::{DiffInline, DiffLayout, DiffViewElement, TreeItem, diff_view};
use nsh_core::prelude::*;

struct DirNode {
    id: String,
    label: String,
    dirs: HashMap<String, usize>,
    files: Vec<(String, String)>,
}

pub(crate) fn files_tree(files: &[FileSummary]) -> Vec<TreeItem> {
    let mut arena = vec![DirNode {
        id: String::new(),
        label: String::new(),
        dirs: HashMap::new(),
        files: Vec::new(),
    }];
    let mut prefix = String::new();
    for file in files {
        let mut path = file.path.as_str();
        prefix.clear();
        let mut current = 0usize;
        while let Some((segment, rest)) = path.split_once('/') {
            prefix.push_str(segment);
            prefix.push('/');
            let next = if let Some(&existing) = arena[current].dirs.get(segment) {
                existing
            } else {
                let id = arena.len();
                arena.push(DirNode {
                    id: prefix.clone(),
                    label: segment.to_owned(),
                    dirs: HashMap::new(),
                    files: Vec::new(),
                });
                arena[current].dirs.insert(segment.to_owned(), id);
                id
            };
            current = next;
            path = rest;
        }
        arena[current]
            .files
            .push((file.path.clone(), path.to_owned()));
    }

    fn materialize(arena: &mut [DirNode], idx: usize) -> Vec<TreeItem> {
        let dir_indices: Vec<usize> = arena[idx].dirs.values().copied().collect();
        let files = std::mem::take(&mut arena[idx].files);

        let mut dirs: Vec<TreeItem> = dir_indices
            .into_iter()
            .map(|child| {
                let id = std::mem::take(&mut arena[child].id);
                let label = std::mem::take(&mut arena[child].label);
                let children = materialize(arena, child);
                TreeItem::new(id, label).children(children)
            })
            .collect();
        dirs.sort_by(|left, right| left.label.as_ref().cmp(right.label.as_ref()));

        let mut leaves: Vec<TreeItem> = files
            .into_iter()
            .map(|(id, label)| TreeItem::new(id, label))
            .collect();
        leaves.sort_by(|left, right| left.label.as_ref().cmp(right.label.as_ref()));

        dirs.extend(leaves);
        dirs
    }

    materialize(&mut arena, 0)
}

pub(crate) fn first_file(items: &[TreeItem]) -> Option<SharedString> {
    let mut item = items.first()?;
    while let Some(child) = item.children.first() {
        item = child;
    }
    Some(item.id.clone())
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct FileTreeStatus {
    kind: FileStatus,
    old_path: Option<SharedString>,
}

impl FileTreeStatus {
    fn label(&self) -> SharedString {
        match (self.kind, self.old_path.as_deref()) {
            (FileStatus::Added, _) => t!("diff.fileStatus.added"),
            (FileStatus::Modified, _) => t!("diff.fileStatus.modified"),
            (FileStatus::Deleted, _) => t!("diff.fileStatus.deleted"),
            (FileStatus::Renamed, Some(path)) => t!("diff.fileStatus.renamedFrom", path = path),
            (FileStatus::Renamed, None) => t!("diff.fileStatus.renamed"),
            (FileStatus::Copied, Some(path)) => t!("diff.fileStatus.copiedFrom", path = path),
            (FileStatus::Copied, None) => t!("diff.fileStatus.copied"),
            (FileStatus::Untracked, _) => t!("diff.fileStatus.untracked"),
        }
        .into()
    }
}

pub(crate) fn file_tree_statuses(files: &[FileSummary]) -> HashMap<SharedString, FileTreeStatus> {
    files
        .iter()
        .map(|file| {
            (
                SharedString::from(file.path.clone()),
                FileTreeStatus {
                    kind: file.kind,
                    old_path: file.old_path.clone().map(SharedString::from),
                },
            )
        })
        .collect()
}

pub(crate) fn file_tree_row(
    entry: &nsh_base::TreeEntry,
    expanded: Signal<Vec<SharedString>>,
    status: Option<FileTreeStatus>,
) -> impl IntoElement + use<> {
    use crate::chrome::{self, glyph};

    let id = entry.id.clone();
    let is_open = move || expanded.with(|ids| ids.contains(&id));
    let row = view()
        .flex_row()
        .min_w(px(0.0))
        .items_center()
        .gap(px(6.0))
        .pl(px(entry.depth as f32 * 12.0))
        .child(
            view().w(px(12.0)).flex_none().child(
                entry
                    .folder
                    .then(|| chrome::disclosure_icon(is_open.clone(), 12.0)),
            ),
        );
    let icon = if entry.folder {
        dynamic(move || {
            chrome::icon(
                if is_open() {
                    glyph::OPEN_FOLDER
                } else {
                    glyph::FOLDER
                },
                14.0,
            )
        })
        .into_element()
    } else if let Some(status) = status {
        let (glyph, class) = match status.kind {
            FileStatus::Added => (glyph::FILE_PLUS, "text-green-700 dark:text-green-400"),
            FileStatus::Modified => (glyph::DIFF, "text-foreground"),
            FileStatus::Deleted => (glyph::FILE_MINUS, "text-destructive"),
            FileStatus::Renamed => (glyph::FILE_OUTPUT, "text-foreground"),
            FileStatus::Copied => (glyph::COPY, "text-foreground"),
            FileStatus::Untracked => (glyph::FILE_QUESTION_MARK, "text-muted-foreground"),
        };
        // Keep TreeItem.label as the filename for the tree's typeahead.
        let accessible = status.clone();
        view()
            .flex_none()
            .role(AccessibilityRole::Image)
            .label(move || accessible.label())
            .tooltip(chrome::tooltip_label(move || status.label()))
            .child(chrome::icon(glyph, 14.0).app_class(class))
            .into_element()
    } else {
        chrome::icon(glyph::FILE, 14.0).into_element()
    };
    row.child(icon)
        .child(text(entry.label.clone()).flex_1().min_w(px(0.0)).truncate())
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

pub(crate) const HISTORY_ROW_HEIGHT: f32 = 29.0;
const MID_ROW: f32 = HISTORY_ROW_HEIGHT / 2.0;
const NODE_RADIUS: f32 = 3.3;
const MIN_GRAPH_WIDTH: f32 = 72.0;
pub(crate) const ROW_ACCENT_BORDER_WIDTH: f32 = 3.0;
const COLUMN_GAP: f32 = 8.0;
const TABLE_TRAILING_PADDING: f32 = 8.0;

#[derive(Clone, Copy, PartialEq)]
struct ColumnWidths {
    commit: f32,
    refs: f32,
    author: f32,
    time: f32,
}

impl ColumnWidths {
    fn for_viewport(width: f32) -> Self {
        if width >= 875.0 {
            Self {
                commit: 112.0,
                refs: 152.0,
                author: 116.0,
                time: 104.0,
            }
        } else if width >= 675.0 {
            Self {
                commit: 78.0,
                refs: 113.0,
                author: 86.0,
                time: 80.0,
            }
        } else if width >= 485.0 {
            Self {
                commit: 70.0,
                refs: 92.0,
                author: 0.0,
                time: 70.0,
            }
        } else {
            Self {
                commit: 70.0,
                refs: 0.0,
                author: 0.0,
                time: 0.0,
            }
        }
    }

    fn reserved(self) -> f32 {
        // `commit` is always > 0 and sits beside `subject`, so `k` visible fixed columns yield `k` gaps.
        let fixed_and_gaps: f32 = [self.commit, self.refs, self.author, self.time]
            .into_iter()
            .filter(|width| *width > 0.0)
            .map(|width| width + COLUMN_GAP)
            .sum();
        ROW_ACCENT_BORDER_WIDTH + fixed_and_gaps + TABLE_TRAILING_PADDING
    }
}

fn table_min_width(viewport: f32, graph_width: f32) -> f32 {
    graph_width + ColumnWidths::for_viewport(viewport).reserved()
}

fn fixed_cell(width: impl Fn() -> f32 + Copy + 'static, content: impl IntoElement) -> View {
    view()
        .flex_none()
        .min_w(px(0.0))
        .w(move || px(width()))
        .overflow_hidden()
        .style_when(move || width() == 0.0, |style| style.hidden())
        .child(content)
}

fn table_columns(
    viewport: Signal<f32>,
    commit: impl IntoElement,
    subject: impl IntoElement,
    refs: impl IntoElement,
    author: impl IntoElement,
    time: impl IntoElement,
) -> impl IntoElement {
    let widths = computed(move || ColumnWidths::for_viewport(viewport.get()));
    view()
        .flex_row()
        .flex_1()
        .min_w(px(0.0))
        .items_center()
        .gap(px(COLUMN_GAP))
        .pr(px(TABLE_TRAILING_PADDING))
        .child(fixed_cell(move || widths.get().commit, commit))
        .child(
            view()
                .flex_1()
                .min_w(px(0.0))
                .overflow_hidden()
                .child(subject),
        )
        .child(fixed_cell(move || widths.get().refs, refs))
        .child(fixed_cell(move || widths.get().author, author))
        .child(fixed_cell(move || widths.get().time, time))
}

pub(crate) fn commit_table(
    list: impl IntoElement,
    viewport: Signal<f32>,
    graph_width: Memo<f32>,
) -> impl IntoElement {
    fn label(key: &'static str) -> Text {
        text(move || nsh_core::t!(key))
            .app_class("text-xs font-semibold text-workbench-muted")
            .truncate()
    }

    view().flex_1().min_w(px(0.0)).min_h(px(0.0)).p_2().child(
        // Keep the card border on an outer wrapper so `scroll().horizontal()`
        // stays borderless; otherwise its border width inflates `scroll_extent`.
        view()
            .flex_1()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_hidden()
            .app_class("rounded-md border border-workbench-divider bg-workbench-panel")
            .child(
                scroll()
                    .horizontal()
                    .flex_1()
                    .min_w(px(0.0))
                    .min_h(px(0.0))
                    .on_layout(move |bounds: &Bounds<Points>| viewport.set(bounds.size.width.0))
                    .child(
                        // Match the borderless scroll viewport via Taffy `w_full()`
                        // rather than feeding `on_layout` width back into `.w(...)`,
                        // avoiding subpixel rounding overflow while still expanding
                        // past the viewport when `table_min_width` exceeds it.
                        view()
                            .flex_none()
                            .w_full()
                            .h_full()
                            .min_h(px(0.0))
                            .min_w(move || px(table_min_width(viewport.get(), graph_width.get())))
                            .child(
                                view()
                                    .h(px(32.0))
                                    .flex_none()
                                    .flex_row()
                                    .items_center()
                                    .border_l(px(ROW_ACCENT_BORDER_WIDTH))
                                    .border_l_color(AdaptiveColor::TRANSPARENT)
                                    .app_class(
                                        "border-b border-workbench-divider bg-workbench-panel",
                                    )
                                    .child(fixed_cell(
                                        move || graph_width.get(),
                                        label("app.historyColumns.graph").pl(px(10.0)),
                                    ))
                                    .child(table_columns(
                                        viewport,
                                        label("app.historyColumns.commit"),
                                        label("app.historyColumns.message"),
                                        label("app.historyColumns.refs"),
                                        label("app.historyColumns.author"),
                                        label("app.historyColumns.time"),
                                    )),
                            )
                            .child(list),
                    ),
            ),
    )
}

pub(crate) fn commit_columns(
    commit: Memo<Option<CommitSummary>>,
    viewport: Signal<f32>,
) -> impl IntoElement {
    table_columns(
        viewport,
        text(move || {
            commit.with(|commit| {
                commit
                    .as_ref()
                    .map(|commit| commit.sha.get(..8).unwrap_or(&commit.sha).to_owned())
                    .unwrap_or_default()
            })
        })
        .app_class(
            "font-mono text-xs text-workbench-muted group-selected/history-row:text-foreground",
        )
        .truncate(),
        dynamic(move || {
            commit.with(|commit| {
                let summary = commit
                    .as_ref()
                    .map(|item| item.message_summary.as_str())
                    .unwrap_or_default();
                let (badge, rest) =
                    match gitwave_core::application::desktop_services::autosquash_prefix(summary) {
                        Some((
                            gitwave_core::application::desktop_services::InteractiveRebaseAction::Fixup,
                            rest,
                        )) => (Some("fixup!"), rest),
                        Some((
                            gitwave_core::application::desktop_services::InteractiveRebaseAction::Squash,
                            rest,
                        )) => (Some("squash!"), rest),
                        _ => (None, summary),
                    };
                if let Some(badge) = badge {
                    view()
                        .flex_row()
                        .min_w(px(0.0))
                        .items_center()
                        .gap_1()
                        .child(
                            view()
                                .flex_none()
                                .px_1()
                                .app_class("rounded-sm border border-workbench-divider bg-muted text-[10px] font-mono text-muted-foreground")
                                .child(text(badge)),
                        )
                        .child(
                            text(rest.to_owned())
                                .min_w(px(0.0))
                                .flex_1()
                                .app_class("text-[13px] group-selected/history-row:font-semibold")
                                .truncate(),
                        )
                        .into_element()
                } else {
                    text(summary.to_owned())
                        .app_class("text-[13px] group-selected/history-row:font-semibold")
                        .truncate()
                        .into_element()
                }
            })
        }),
        dynamic(move || {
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
                        .self_start()
                        .max_w(relative(1.0))
                        .overflow_hidden()
                        .app_class("h-5 flex-row items-center gap-1 rounded-md border border-workbench-divider bg-workbench-selection px-1.5 text-[11px] text-workbench-ink")
                        .tooltip(crate::chrome::tooltip_label(labels.clone()))
                        .child(crate::chrome::icon(glyph, 11.0))
                        .child(text(labels).flex_1().min_w(px(0.0)).truncate())
                })
            })
        }),
        text(move || {
            commit.with(|commit| {
                commit
                    .as_ref()
                    .map(|item| item.author.clone())
                    .unwrap_or_default()
            })
        })
        .app_class("text-xs text-workbench-muted group-selected/history-row:text-foreground")
        .truncate(),
        text(move || {
            commit.with(|commit| {
                commit.as_ref().map_or_else(String::new, |commit| {
                    history_time_label(
                        commit.time,
                        chrono::Local::now().timestamp(),
                        nsh_core::element::locale().language() == "zh",
                    )
                })
            })
        })
        .tabular_nums()
        .app_class("text-xs text-workbench-muted group-selected/history-row:text-foreground")
        .truncate(),
    )
}

pub(crate) fn graph_width(commits: &[CommitSummary]) -> f32 {
    commits
        .iter()
        .map(|commit| commit.lane)
        .max()
        .map_or(MIN_GRAPH_WIDTH, |lane| {
            (lane_x(lane) + 14.0).max(MIN_GRAPH_WIDTH)
        })
}

pub(crate) fn graph_row(commit: &CommitSummary, row: &RowArt, head: bool, radix: bool) -> Painter {
    let dark = nsh_core::element::dark();
    let theme = nsh_base::theme();
    let primary = theme.color("workbench-outline").unwrap_or(theme.ring);
    let lanes: &[AdaptiveColor] = if radix {
        &[
            primary,
            theme.chart_3,
            theme.chart_4,
            theme.chart_2,
            theme.chart_5,
        ]
    } else if dark {
        &[primary, theme.chart_1, theme.chart_5, theme.foreground]
    } else {
        &[
            primary,
            theme.chart_3,
            theme.chart_5,
            theme.chart_4,
            theme.foreground,
        ]
    };
    let color_for_mode = |color: AdaptiveColor| if dark { color.dark } else { color.light };
    let lane_color = |lane: u32| color_for_mode(lanes[lane as usize % lanes.len()]);
    let surface = color_for_mode(theme.color("workbench-panel").unwrap_or(theme.background));
    let color = if head {
        color_for_mode(primary)
    } else {
        lane_color(commit.lane)
    };
    let node = lane_x(commit.lane);
    let mut painter = Painter::new().line_width(1.4);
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
    let radius = if head { NODE_RADIUS + 0.8 } else { NODE_RADIUS };
    let filled = head || dark || commit.parents.len() > 1;
    painter = painter
        .fill_style(if filled { color } else { surface })
        .stroke_style(color)
        .begin_path()
        .arc(node, MID_ROW, radius, 0.0, std::f32::consts::TAU)
        .fill()
        .stroke();
    if commit.parents.len() > 1 {
        painter = painter
            .stroke_style(color)
            .begin_path()
            .arc(node, MID_ROW, radius + 2.0, 0.0, std::f32::consts::TAU)
            .stroke();
    }
    painter
}

fn lane_x(lane: u32) -> f32 {
    25.0 + 18.0 * lane as f32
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

    #[test]
    fn first_diff_is_from_the_first_directory() {
        let files =
            ["README.md", "docs/greeting.txt", "other/greeting.txt"].map(|path| FileSummary {
                path: path.to_owned(),
                old_path: None,
                old_path_is_lossy: false,
                kind: FileStatus::Added,
                additions: 1,
                deletions: 0,
                line_counts_known: true,
            });
        let items = files_tree(&files);
        assert_eq!(first_file(&items).as_deref(), Some("docs/greeting.txt"));
        assert_eq!(items[0].id.as_ref(), "docs/");
    }

    #[test]
    fn file_tree_statuses_use_full_paths_and_keep_move_sources() {
        let files = [
            ("src/config.txt", FileStatus::Modified, None),
            ("tests/config.txt", FileStatus::Renamed, Some("legacy.txt")),
            (
                "examples/config.txt",
                FileStatus::Copied,
                Some("src/config.txt"),
            ),
        ]
        .map(|(path, kind, old_path)| FileSummary {
            path: path.to_owned(),
            old_path: old_path.map(str::to_owned),
            old_path_is_lossy: false,
            kind,
            additions: 0,
            deletions: 0,
            line_counts_known: false,
        });
        let statuses = file_tree_statuses(&files);
        for file in &files {
            let status = &statuses[&SharedString::from(file.path.clone())];
            assert_eq!(status.kind, file.kind);
            assert_eq!(status.old_path.as_deref(), file.old_path.as_deref());
        }
        assert!(!statuses.contains_key(&SharedString::from("src/")));
    }

    #[test]
    fn files_tree_sorts_directories_before_files_at_scale() {
        let mut files = Vec::new();
        for dir in (0..50).rev() {
            for file in (0..40).rev() {
                files.push(FileSummary {
                    path: format!("pkg/d-{dir:02}/f-{file:02}.rs"),
                    old_path: None,
                    old_path_is_lossy: false,
                    kind: FileStatus::Modified,
                    additions: 0,
                    deletions: 0,
                    line_counts_known: false,
                });
            }
        }
        files.push(FileSummary {
            path: "a-root.txt".to_owned(),
            old_path: None,
            old_path_is_lossy: false,
            kind: FileStatus::Added,
            additions: 1,
            deletions: 0,
            line_counts_known: true,
        });

        let items = files_tree(&files);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id.as_ref(), "pkg/");
        assert_eq!(items[1].id.as_ref(), "a-root.txt");
        assert_eq!(items[0].children.len(), 50);
        assert_eq!(items[0].children[0].id.as_ref(), "pkg/d-00/");
        assert_eq!(items[0].children[0].children.len(), 40);
        assert_eq!(first_file(&items).as_deref(), Some("pkg/d-00/f-00.rs"));
    }

    #[test]
    fn table_min_width_accounts_for_row_border_gaps_and_trailing_padding() {
        assert_eq!(table_min_width(900.0, MIN_GRAPH_WIDTH), 599.0);
        assert_eq!(table_min_width(875.0, MIN_GRAPH_WIDTH), 599.0);
        assert_eq!(table_min_width(874.9, MIN_GRAPH_WIDTH), 472.0);
        assert_eq!(table_min_width(700.0, MIN_GRAPH_WIDTH), 472.0);
        assert_eq!(table_min_width(675.0, MIN_GRAPH_WIDTH), 472.0);
        assert_eq!(table_min_width(674.9, MIN_GRAPH_WIDTH), 339.0);
        assert_eq!(table_min_width(500.0, MIN_GRAPH_WIDTH), 339.0);
        assert_eq!(table_min_width(485.0, MIN_GRAPH_WIDTH), 339.0);
        assert_eq!(table_min_width(484.9, MIN_GRAPH_WIDTH), 161.0);
        assert_eq!(table_min_width(400.0, MIN_GRAPH_WIDTH), 161.0);
    }

    #[test]
    fn horizontal_scroll_table_fits_viewport_without_overflow_and_expands_for_wide_graph() {
        use nsh_core::{
            ApproxTextEngine, Core, MountItem, Op, Points, Prop, ROOT_ID, Size, Style, StylePatch,
            StyleValue, Tag,
        };

        struct LayoutMetrics {
            scroll_w: f32,
            content_w: f32,
            table_w: f32,
            scroll_h: f32,
            content_h: f32,
            table_h: f32,
        }

        fn style_op(id: u32, props: &[(&str, StyleValue<'_>)]) -> Op {
            let mut style = Box::<Style>::default();
            let mut patch = StylePatch::default();
            for &(key, value) in props {
                patch.set(&mut style, key, value).unwrap();
            }
            Op::SetStyle { id, style, patch }
        }

        fn layout_metrics(viewport_width: f32, graph_width: f32) -> LayoutMetrics {
            let mut core = Core::new(
                ApproxTextEngine,
                Size {
                    width: Points(viewport_width),
                    height: Points(600.0),
                },
            );
            let inner_viewport = (viewport_width - 2.0).max(0.0);
            let min_width = table_min_width(inner_viewport, graph_width);
            let ops = [
                Op::Create {
                    id: 2,
                    tag: Tag::View,
                },
                style_op(
                    2,
                    &[
                        ("flexGrow", StyleValue::Number(1.0)),
                        ("flexShrink", StyleValue::Number(1.0)),
                        ("minWidth", StyleValue::Number(0.0)),
                        ("minHeight", StyleValue::Number(0.0)),
                        ("borderWidth", StyleValue::Number(1.0)),
                        ("overflow", StyleValue::Str("hidden")),
                    ],
                ),
                Op::Insert {
                    parent: ROOT_ID,
                    child: 2,
                    before: None,
                },
                Op::Create {
                    id: 4,
                    tag: Tag::Scroll,
                },
                Op::SetProp {
                    id: 4,
                    prop: Prop::Horizontal(true),
                },
                style_op(
                    4,
                    &[
                        ("flexGrow", StyleValue::Number(1.0)),
                        ("flexShrink", StyleValue::Number(1.0)),
                        ("minWidth", StyleValue::Number(0.0)),
                        ("minHeight", StyleValue::Number(0.0)),
                    ],
                ),
                Op::Insert {
                    parent: 2,
                    child: 4,
                    before: None,
                },
                Op::Create {
                    id: 6,
                    tag: Tag::View,
                },
                style_op(
                    6,
                    &[
                        ("flexGrow", StyleValue::Number(0.0)),
                        ("flexShrink", StyleValue::Number(0.0)),
                        ("width", StyleValue::Str("100%")),
                        ("height", StyleValue::Str("100%")),
                        ("minHeight", StyleValue::Number(0.0)),
                        ("minWidth", StyleValue::Number(min_width)),
                    ],
                ),
                Op::Insert {
                    parent: 4,
                    child: 6,
                    before: None,
                },
                Op::Create {
                    id: 8,
                    tag: Tag::View,
                },
                style_op(
                    8,
                    &[
                        ("flexShrink", StyleValue::Number(0.0)),
                        ("height", StyleValue::Number(32.0)),
                    ],
                ),
                Op::Insert {
                    parent: 6,
                    child: 8,
                    before: None,
                },
                Op::Create {
                    id: 10,
                    tag: Tag::View,
                },
                style_op(
                    10,
                    &[
                        ("flexGrow", StyleValue::Number(1.0)),
                        ("flexShrink", StyleValue::Number(1.0)),
                        ("minHeight", StyleValue::Number(0.0)),
                        ("overflow", StyleValue::Str("hidden")),
                    ],
                ),
                Op::Insert {
                    parent: 6,
                    child: 10,
                    before: None,
                },
            ];
            for op in ops {
                core.apply(op).unwrap();
            }
            let batch = core.commit().unwrap();
            let scroll_frame = batch
                .items
                .iter()
                .find_map(|item| match item {
                    MountItem::Frame { id: 4, frame } => Some(frame.size),
                    _ => None,
                })
                .unwrap();
            let scroll_content = batch
                .items
                .iter()
                .find_map(|item| match item {
                    MountItem::ScrollContent { id: 4, size } => Some(*size),
                    _ => None,
                })
                .unwrap();
            let table_frame = batch
                .items
                .iter()
                .find_map(|item| match item {
                    MountItem::Frame { id: 6, frame } => Some(frame.size),
                    _ => None,
                })
                .unwrap();
            LayoutMetrics {
                scroll_w: scroll_frame.width.0,
                content_w: scroll_content.width.0,
                table_w: table_frame.width.0,
                scroll_h: scroll_frame.height.0,
                content_h: scroll_content.height.0,
                table_h: table_frame.height.0,
            }
        }

        for viewport_w in [1024.0_f32, 1023.4_f32] {
            let m = layout_metrics(viewport_w, MIN_GRAPH_WIDTH);
            assert!(
                m.content_w <= m.scroll_w,
                "expected no horizontal overflow at viewport {viewport_w}: scroll={}, content={}",
                m.scroll_w,
                m.content_w
            );
            assert_eq!(m.content_w, m.scroll_w);
            assert_eq!(m.table_w, m.scroll_w);
            assert!(m.content_h <= m.scroll_h);
            assert_eq!(m.table_h, m.scroll_h);
        }

        let m = layout_metrics(1024.0, 700.0);
        let expected_wide = table_min_width(1022.0, 700.0);
        assert_eq!(expected_wide, 1227.0);
        assert!(m.content_w > m.scroll_w);
        assert_eq!(m.content_w, expected_wide);
        assert_eq!(m.table_w, expected_wide);
        assert!(m.content_h <= m.scroll_h);
    }
}
