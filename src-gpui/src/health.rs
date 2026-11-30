//! Local repository health metrics in the navigator.
use crate::{
    history::Repository,
    locale::{self, health as text},
};
use gitwave_core::{
    application::use_cases::selected_repo_path,
    infrastructure::git::health::{HealthReport, collect_health},
};
use gpui_kit::{component::tooltip::Tooltip, prelude::*, *};

pub struct Panel {
    target: Repository,
    expanded: bool,
    report: Option<HealthReport>,
    error: Option<String>,
    active: bool,
    query: Option<Task<()>>,
    cache_expiry: Option<Task<()>>,
}

impl Panel {
    pub fn new(target: Repository, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut panel = Self {
            target,
            expanded: false,
            report: None,
            error: None,
            active: true,
            query: None,
            cache_expiry: None,
        };
        cx.observe_window_visibility(window, |panel, visibility, _, cx| {
            if visibility == WindowVisibility::Visible {
                panel.refresh(cx);
            }
        })
        .detach();
        panel.refresh(cx);
        panel
    }

    pub fn deactivate(&mut self, cx: &mut Context<Self>) {
        self.active = false;
        self.expanded = false;
        self.query = None;
        // The release's QueryClient keeps an unobserved report for five minutes.
        self.cache_expiry = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(300))
                .await;
            _ = this.update(cx, |panel, _| {
                panel.report = None;
                panel.error = None;
                panel.cache_expiry = None;
            });
        }));
    }

    pub fn activate(&mut self, cx: &mut Context<Self>) {
        self.active = true;
        self.cache_expiry = None;
        self.refresh(cx);
    }

    pub fn invalidate(&mut self, cx: &mut Context<Self>) {
        self.query = None;
        self.refresh(cx);
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.active || self.query.is_some() {
            return;
        }
        if self.report.is_none() && self.error.take().is_some() {
            cx.notify();
        }
        let target = self.target.clone();
        self.query = Some(cx.spawn(async move |this, cx| {
            // Match the React Query client's initial attempt and three retries.
            for delay in [0, 1, 2, 4] {
                if delay != 0 {
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(delay))
                        .await;
                }
                let repo = target.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let path = selected_repo_path(&repo.core, &repo.workspace, &repo.repo)?;
                        collect_health(&repo.core.open_repo(&path)?, 30)
                    })
                    .await;
                if result.is_err() && delay != 4 {
                    continue;
                }
                _ = this.update(cx, |panel, cx| {
                    match result {
                        Ok(report) => {
                            panel.report = Some(report);
                            panel.error = None;
                        }
                        Err(error) => {
                            panel.expanded = false;
                            panel.error = Some(locale::app_error(&error));
                        }
                    }
                    panel.query = None;
                    cx.notify();
                });
                break;
            }
        }));
    }
}

fn metric(key: &'static str, value: String, warning: bool, detail: Option<&'static str>) -> Div {
    let label = text(key);
    let title = detail.unwrap_or(&value).to_owned();
    div()
        .flex()
        .min_w_0()
        .items_baseline()
        .gap_2()
        .px_2()
        .py_1()
        .text_size(px(11.))
        .line_height(px(13.75))
        .child(
            div()
                .flex_none()
                .text_color(rgb(if warning {
                    0xf5a524
                } else {
                    crate::palette::text_muted()
                }))
                .child(label),
        )
        .child(
            div()
                .id(key)
                .role(Role::Paragraph)
                .aria_label(format!("{label} {value}"))
                .flex_1()
                .min_w_0()
                .truncate()
                .text_right()
                .text_color(rgb(if warning {
                    0xf5a524
                } else {
                    crate::palette::text_secondary()
                }))
                .when(warning, |d| d.font_weight(FontWeight::MEDIUM))
                .tooltip(move |w, cx| Tooltip::new(title.clone()).build(w, cx))
                .child(value),
        )
}

fn megabytes(bytes: u64) -> String {
    // The release first reads the JSON number as binary64, then toFixed(1)
    // rounds the fractional megabytes up at exact positive halfway values.
    const MIB: u128 = 1 << 20;
    let tenths = ((bytes as f64 as u128) * 10 + MIB / 2) / MIB;
    format!("{}.{}", tenths / 10, tenths % 10)
}

fn metrics(report: &HealthReport, scale: f32) -> Div {
    let unpushed = match report.unpushed {
        None => text("values.noUpstream").to_owned(),
        Some(0) => text("values.inSync").to_owned(),
        Some(n) => text("values.unpushedCommits").replace("{{n}}", &n.to_string()),
    };
    let residue = !report.conflict_residue.is_empty();
    let stale = !report.stale_branches.is_empty();
    let large = !report.large_files.is_empty();
    let files = if large {
        report
            .large_files
            .iter()
            .map(|f| format!("{} ({} MB)", f.path, megabytes(f.size_bytes)))
            .collect::<Vec<_>>()
            .join(", ")
    } else {
        text("values.noneLarge").to_owned()
    };
    let rows = [
        metric(
            "metrics.unpushed",
            unpushed,
            report.unpushed.is_some_and(|n| n > 0),
            None,
        ),
        metric(
            "metrics.conflictResidue",
            if residue {
                report.conflict_residue.join(", ")
            } else {
                locale::label("None", "无").into()
            },
            residue,
            Some(text("details.conflictResidue")),
        ),
        metric(
            "metrics.dirtyFiles",
            report.dirty_files.to_string(),
            false,
            None,
        ),
        metric(
            "metrics.staleBranches",
            if stale {
                report.stale_branches.join(", ")
            } else {
                text("values.noneStale").into()
            },
            stale,
            None,
        ),
        metric("metrics.largeFiles", files, large, None),
        metric(
            "metrics.branchesTags",
            format!("{} / {}", report.branch_count, report.tag_count),
            false,
            None,
        ),
    ];
    // In the release WebKit lays out these rows at 21 points on macOS.
    // The Linux and Windows rows advance by 21.75px on a continuous grid.
    let row_height = if cfg!(target_os = "macos") {
        21.0
    } else {
        21.75
    };
    let edge = |i: usize| (i as f32 * row_height * scale).floor() / scale;
    div().flex().flex_col().children(
        rows.into_iter()
            .enumerate()
            .map(|(i, row)| row.h(px(edge(i + 1) - edge(i)))),
    )
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(error) = &self.error {
            return div()
                .id("health-error")
                .role(Role::Paragraph)
                .aria_label(error.clone())
                .px_2()
                .py_1()
                .text_size(px(12.))
                .text_color(rgb(0xff383c))
                .line_height(px(16.))
                .child(error.clone())
                .into_any_element();
        }
        let residue = self
            .report
            .as_ref()
            .filter(|r| !r.conflict_residue.is_empty());
        let summary = match &self.report {
            None => text("measuring").to_owned(),
            Some(_) if residue.is_some() => text("summary.residue").to_owned(),
            Some(r) if r.dirty_files > 0 => {
                text("summary.changes").replace("{{count}}", &r.dirty_files.to_string())
            }
            Some(_) => text("summary.clean").to_owned(),
        };
        let title = text("title");
        let expanded = self.expanded;
        let button = gpui_kit::base::Button::new("repository-health")
            .accessibility_label(format!("{title} {summary}"))
            .aria_expanded(expanded)
            .cursor_pointer()
            .flex()
            .w_full()
            .min_h(px(32.))
            .items_center()
            .gap_2()
            .text_size(px(12.))
            .text_color(rgb(crate::palette::text_secondary()))
            .child(crate::history::icon("activity", 14.))
            .child(div().flex_none().child(title))
            .child(
                div()
                    .id("health-summary")
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_right()
                    .text_size(px(11.))
                    .text_color(rgb(if residue.is_some() {
                        0xff383c
                    } else {
                        crate::palette::text_muted()
                    }))
                    .when_some(residue, |d, r| {
                        let detail = r.conflict_residue.join(", ");
                        d.tooltip(move |w, cx| Tooltip::new(detail.clone()).build(w, cx))
                    })
                    .child(summary),
            )
            .child(
                svg()
                    .path(if expanded {
                        "icons/chevron-up.svg"
                    } else {
                        "icons/chevron-down.svg"
                    })
                    .size(px(12.))
                    .text_color(rgb(crate::palette::text_muted())),
            )
            .on_click(cx.listener(|panel, _, _, cx| {
                panel.expanded = !panel.expanded;
                cx.notify();
            }));
        div()
            .px_3()
            .pb_1()
            .child(button)
            .when(expanded, |d| match &self.report {
                Some(report) => d.child(metrics(report, window.scale_factor())),
                None => d.child(
                    div()
                        .px_2()
                        .py_1()
                        .italic()
                        .text_size(px(12.))
                        .text_color(rgb(crate::palette::text_muted()))
                        .child(text("measuring")),
                ),
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::megabytes;
    #[test]
    fn large_file_labels_match_javascript_decimal_rounding() {
        assert_eq!(megabytes(1 << 20), "1.0");
        assert_eq!(megabytes(5 << 18), "1.3");
        assert_eq!(megabytes(9_007_199_255_003_135), "8589934592.3");
    }
}
