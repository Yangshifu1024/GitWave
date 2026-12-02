use crate::{
    diff::{self, LoadedPatch, Patch},
    history::Repository,
    locale, stash_confirm,
    stash_panel::{Panel, action_text, text, title},
    ui,
};
use gitwave_core::{
    application::use_cases::{DiffPreviewRequest, get_stash_diff},
    domain::{
        diff::FileDiff,
        stash::{StashAction, StashEntry},
    },
    infrastructure::git::diff::DiffSummary,
};
use gpui_kit::{
    base::Button,
    component::{WindowExt, dialog::DialogButtonProps, tooltip::Tooltip},
    prelude::*,
    *,
};
use std::sync::Arc;

pub fn open(
    target: Repository,
    entry: StashEntry,
    panel: Entity<Panel>,
    window: &mut Window,
    cx: &mut App,
) {
    let heading = title(&entry);
    let close = cx.focus_handle();
    let initial = cx.focus_handle();
    let heading_focus = initial.clone();
    let detail = cx.new(|cx| {
        cx.observe_in(&panel, window, |view: &mut Detail, panel, window, cx| {
            if !view.closed && !panel.read(cx).inspecting(&view.entry) {
                view.close();
                if panel.read(cx).is_active() {
                    window.close_dialog(cx);
                } else {
                    window.close_all_dialogs(cx);
                }
            }
            cx.notify();
        })
        .detach();
        let mut view = Detail {
            target,
            panel: panel.clone(),
            entry,
            summary: None,
            error: None,
            selected: None,
            patch: None,
            patch_task: None,
            request: 0,
            split: false,
            expanded: false,
            closed: false,
        };
        view.load(cx);
        view
    });
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        let close_focus = close.clone();
        let dismissed = detail.clone();
        let panel = panel.clone();
        dialog
            .centered()
            .width((window.viewport_size().width * 0.92).min(px(1200.)))
            .rounded(px(12.))
            .bg(rgb(crate::palette::elevated()))
            .border_color(rgb(crate::palette::border()))
            .close_button(false)
            .title(
                div()
                    .relative()
                    .h(px(24.))
                    .child(
                        div()
                            .id("stash-detail-title")
                            .role(Role::Heading)
                            .aria_level(2)
                            .track_focus(&heading_focus)
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(15.5))
                            .line_height(px(24.))
                            .pr_8()
                            .truncate()
                            .child(heading.clone()),
                    )
                    .child(ui::dialog_close(cx, &close)),
            )
            .button_props(
                DialogButtonProps::default()
                    .on_ok(move |_, window, _| close_focus.is_focused(window)),
            )
            .on_close(move |_, _, cx| {
                dismissed.update(cx, |view, _| view.close());
                panel.update(cx, |view, cx| view.close_detail(cx));
            })
            .child(detail.clone())
    });
    initial.focus(window, cx);
}

struct Detail {
    target: Repository,
    panel: Entity<Panel>,
    entry: StashEntry,
    summary: Option<DiffSummary>,
    error: Option<String>,
    selected: Option<usize>,
    patch: Option<Result<Arc<Patch>, String>>,
    patch_task: Option<Task<()>>,
    request: u64,
    split: bool,
    expanded: bool,
    closed: bool,
}

impl Detail {
    fn close(&mut self) {
        self.closed = true;
        self.patch_task = None;
        self.patch = None;
    }

    fn footer(&self, cx: &Context<Self>) -> Div {
        let available = self.panel.read(cx).can_request(cx);
        div().mt(px(20.)).flex().justify_end().gap_2().children(
            [StashAction::Drop, StashAction::Pop, StashAction::Apply].map(|action| {
                let (label, hint, _) = action_text(action);
                let panel = self.panel.clone();
                let entry = self.entry.clone();
                let button = ui::button(cx, label, available, move |_, window, cx| {
                    panel.update(cx, |view, cx| {
                        view.request_action(entry.clone(), action, true, window, cx)
                    });
                })
                .when(available, |button| {
                    button.tooltip(move |window, cx| Tooltip::new(hint).build(window, cx))
                });
                match action {
                    StashAction::Apply => ui::primary(cx, button),
                    StashAction::Pop => button,
                    StashAction::Drop => stash_confirm::danger(button),
                }
            }),
        )
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let target = self.target.clone();
        let oid = self.entry.oid.clone();
        let work = cx.background_executor().spawn(async move {
            let mut summary = get_stash_diff(
                &target.core,
                &target.workspace,
                Some(&target.repo),
                &oid,
                None,
            )?;
            for file in &mut summary.files {
                file.hunks = Vec::new();
            }
            Ok::<_, gitwave_core::domain::error::AppError>(summary)
        });
        cx.spawn(async move |owner, cx| {
            let result = work.await;
            _ = owner.update(cx, |view, cx| {
                if view.closed {
                    return;
                }
                match result {
                    Ok(summary) => {
                        let populated = !summary.files.is_empty();
                        view.summary = Some(summary);
                        if populated {
                            view.select(0, cx);
                        }
                    }
                    Err(error) => view.error = Some(locale::app_error(&error)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.selected == Some(index) {
            return;
        }
        self.selected = Some(index);
        self.expanded = false;
        self.load_patch(cx);
    }

    fn load_patch(&mut self, cx: &mut Context<Self>) {
        let Some(file) = self
            .selected
            .and_then(|i| self.summary.as_ref()?.files.get(i))
        else {
            return;
        };
        self.patch = None;
        self.request += 1;
        let request = self.request;
        let target = self.target.clone();
        let options = DiffPreviewRequest {
            compare: None,
            path: Some(file.path.clone()),
            staged: None,
            commit_oid: None,
            stash_oid: Some(self.entry.oid.clone()),
            expanded: self.expanded,
        };
        let work = cx
            .background_executor()
            .spawn(async move { LoadedPatch::load(&target, &options, None).await });
        self.patch_task = Some(cx.spawn(async move |owner, cx| {
            let result = work.await;
            _ = owner.update(cx, |view, cx| {
                if !view.closed && view.request == request {
                    view.patch = Some(
                        result
                            .map(|preview| preview.mount(None, cx))
                            .map_err(|error| locale::app_error(&error)),
                    );
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    fn file(&self, file: &FileDiff, index: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let untracked = file.untracked == Some(true);
        let (mark, color) = match (untracked, file.old_sha.is_some(), file.new_sha.is_some()) {
            (true, _, _) => ("?", crate::palette::accent()),
            (_, false, _) => ("A", 0x22834c),
            (_, _, false) => ("D", 0xc53e51),
            _ => ("M", 0x9e6700),
        };
        let selected = self.selected == Some(index);
        Button::new(("stash-detail-file", index))
            .role(Role::ListBoxOption)
            .aria_selected(selected)
            .accessibility_label(file.path.clone())
            .w_full()
            .h(px(32.))
            .px_2()
            .rounded(px(6.))
            .flex()
            .items_center()
            .gap_2()
            .when(selected, |row| row.bg(rgb(crate::palette::selection())))
            .when(!selected, |row| {
                row.hover(|row| row.bg(rgb(crate::palette::secondary())))
            })
            .focus_visible(|row| row.border_1().border_color(rgb(crate::palette::accent())))
            .child(
                div()
                    .w(px(14.))
                    .flex_none()
                    .text_center()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(color))
                    .child(mark),
            )
            .child(div().min_w_0().flex_1().truncate().child(file.path.clone()))
            .when(untracked, |row| {
                row.child(
                    div()
                        .flex_none()
                        .rounded(px(3.))
                        .bg(rgb(crate::palette::selection()))
                        .px_1()
                        .text_size(px(10.))
                        .text_color(rgb(crate::palette::accent()))
                        .child(text("untracked")),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap_1p5()
                    .font(crate::fonts::mono())
                    .child(
                        div()
                            .text_color(rgb(0x16924b))
                            .child(format!("+{}", file.additions)),
                    )
                    .child(
                        div()
                            .text_color(rgb(0xd22f48))
                            .child(format!("-{}", file.deletions)),
                    ),
            )
            .on_click(cx.listener(move |view, _, _, cx| view.select(index, cx)))
    }

    fn render_patch(&self, cx: &Context<Self>) -> AnyElement {
        let Some(file) = self
            .selected
            .and_then(|i| self.summary.as_ref()?.files.get(i))
        else {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_1()
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .child(text("detailNoFileSelected")),
                )
                .child(
                    div()
                        .text_color(rgb(crate::palette::text_muted()))
                        .child(text("detailNoFileSelectedDescription")),
                )
                .into_any_element();
        };
        match &self.patch {
            Some(Ok(patch)) => diff::viewer_with_notice(
                cx,
                patch,
                file.path.clone(),
                None,
                self.split,
                cx.listener(|view, _, _, cx| {
                    view.split = !view.split;
                    cx.notify();
                }),
                None,
                patch.truncated.then(|| {
                    let text = locale::diff_preview;
                    div()
                        .id("stash-preview-notice")
                        .role(Role::Status)
                        .px_3()
                        .py_2()
                        .flex_none()
                        .bg(rgb(crate::palette::elevated()))
                        .text_color(rgb(crate::palette::text_muted()))
                        .child(text(if patch.too_large {
                            "tooLarge"
                        } else {
                            "truncated"
                        }))
                        .when(self.expanded, |notice| {
                            notice.child(div().mt_1().child(text("limit")))
                        })
                        .when(!self.expanded, |notice| {
                            notice.child(div().mt_1().flex().child(ui::button(
                                cx,
                                text("loadMore"),
                                true,
                                cx.listener(|view, _, _, cx| {
                                    view.expanded = true;
                                    view.load_patch(cx);
                                }),
                            )))
                        })
                        .into_any_element()
                }),
                None,
            ),
            Some(Err(error)) => div()
                .p_3()
                .text_color(rgb(0xc53e51))
                .child(error.clone())
                .into_any_element(),
            None => div().p_3().child(text("detailLoading")).into_any_element(),
        }
    }
}

impl Render for Detail {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let summary = self.summary.as_ref().map(|summary| {
            text("diffSummary")
                .replace("{{files}}", &summary.files.len().to_string())
                .replace("{{additions}}", &summary.total_additions.to_string())
                .replace("{{deletions}}", &summary.total_deletions.to_string())
        });
        let mut files = div()
            .id("stash-detail-files")
            .role(Role::ListBox)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p_1();
        let empty = match (self.error.as_ref(), self.summary.as_ref()) {
            (Some(error), _) => Some((error.clone(), 0xc53e51)),
            (_, None) => Some((
                text("detailLoading").to_owned(),
                crate::palette::text_muted(),
            )),
            (_, Some(summary)) if summary.files.is_empty() => Some((
                text("detailEmptyFiles").to_owned(),
                crate::palette::text_muted(),
            )),
            _ => None,
        };
        if let Some((message, color)) = empty {
            files = files.child(div().px_2().py_1().text_color(rgb(color)).child(message));
        }
        if let Some(summary) = &self.summary {
            for (index, file) in summary.files.iter().enumerate() {
                files = files.child(self.file(file, index, cx));
            }
        }
        let body = div()
            .h(window.viewport_size().height * 0.62)
            .w_full()
            .flex()
            .text_size(px(12.))
            .rounded(px(6.))
            .border_1()
            .border_color(rgb(crate::palette::border()))
            .overflow_hidden()
            .bg(rgb(crate::palette::canvas()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .border_r_1()
                    .border_color(rgb(crate::palette::border()))
                    .child(
                        div()
                            .px_3()
                            .py_2()
                            .border_b_1()
                            .border_color(rgb(crate::palette::border()))
                            .text_color(rgb(crate::palette::text_muted()))
                            .child(summary.unwrap_or_default()),
                    )
                    .child(files),
            )
            .child(
                div()
                    .id(("stash-detail-patch", self.request as usize))
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(self.render_patch(cx)),
            );
        div().flex().flex_col().child(body).child(self.footer(cx))
    }
}
