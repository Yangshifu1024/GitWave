//! Stage or unstage selected lines from a snapshot of one working-copy file.
use crate::{history::Repository, locale, repository::RepoView, ui};
use gitwave_core::{
    application::use_cases::selected_repo_path,
    infrastructure::git::partial::{self, Preview, Selection},
};
use gpui_kit::{
    base::{Button, Checkbox, CheckboxState},
    component::{WindowExt, dialog::DialogButtonProps},
    prelude::*,
    *,
};
use std::collections::BTreeSet;

pub fn title(staged: bool) -> &'static str {
    locale::changes("partial", if staged { "unstage" } else { "stage" })
}

pub fn open(
    repo: Repository,
    path: String,
    staged: bool,
    owner: WeakEntity<RepoView>,
    window: &mut Window,
    cx: &mut App,
) {
    let panel = cx.new(|cx| {
        if let Some(owner) = owner.upgrade() {
            cx.observe_in(&owner, window, |panel: &mut Panel, owner, window, cx| {
                // The original mounts the dialog for the selected file/layer.
                // Applying the final hunk can remove that layer from Changes.
                if !panel.closing && !owner.read(cx).is_partial_target(&panel.path, panel.staged) {
                    panel.closing = true;
                    window.close_dialog(cx);
                } else if !panel.closing {
                    panel.finish_if_ready(cx);
                    cx.notify();
                }
            })
            .detach();
        }
        let mut panel = Panel {
            repo,
            path,
            staged,
            owner,
            preview: None,
            marked: None,
            loading: false,
            applying: false,
            closing: false,
            error: None,
        };
        panel.load(cx);
        panel
    });
    let title = title(staged);
    let initial = cx.focus_handle();
    let head = initial.clone();
    let close = cx.focus_handle();
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        let can_close = !panel.read(cx).applying;
        let close_focus = close.clone();
        let pointer_panel = panel.clone();
        let cancel_panel = panel.clone();
        let confirm_panel = panel.clone();
        let closing_panel = panel.clone();
        let heading = div()
            .id("partial-heading")
            .role(Role::Group)
            .aria_label(title)
            .track_focus(&head)
            .h(px(24.))
            .relative()
            .child(
                div()
                    .id("partial-title")
                    .role(Role::Heading)
                    .aria_level(2)
                    .text_size(px(15.5))
                    .line_height(px(24.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(title),
            )
            .child(
                Button::new("partial-close")
                    .absolute()
                    .right_0()
                    .top_0()
                    .track_focus(&close)
                    .accessibility_label(locale::label("Close", "关闭"))
                    .disabled(!can_close)
                    .size(px(24.))
                    .rounded_full()
                    .bg(rgb(crate::palette::secondary()))
                    .hover(|d| d.bg(rgb(crate::palette::elevated())))
                    .child(crate::history::icon("x", 14.))
                    .on_click(move |_, window, cx| {
                        if !pointer_panel.read(cx).applying {
                            pointer_panel.update(cx, |panel, _| panel.closing = true);
                            window.close_dialog(cx);
                        }
                    }),
            );
        ui::dialog_surface(cx, dialog, window, title, 0.9, 640., panel.clone())
            .title(heading)
            .close_button(false)
            .overlay_closable(can_close)
            .button_props(
                DialogButtonProps::default()
                    .on_cancel(move |_, _, cx| !cancel_panel.read(cx).applying)
                    .on_ok(move |_, window, cx| {
                        !confirm_panel.read(cx).applying && close_focus.is_focused(window)
                    }),
            )
            .on_close(move |_, _, cx| closing_panel.update(cx, |panel, _| panel.closing = true))
    });
    initial.focus(window, cx);
}

struct Panel {
    repo: Repository,
    path: String,
    staged: bool,
    owner: WeakEntity<RepoView>,
    preview: Option<Preview>,
    marked: Option<Marked>,
    loading: bool,
    applying: bool,
    closing: bool,
    error: Option<String>,
}

struct Marked {
    token: SharedString,
    hunk: usize,
    lines: BTreeSet<usize>,
}

impl Panel {
    fn load(&mut self, cx: &mut Context<Self>) {
        if self.loading || self.closing {
            return;
        }
        self.loading = true;
        self.marked = None;
        self.error = None;
        let repo = self.repo.clone();
        let path = self.path.clone();
        let staged = self.staged;
        let task = cx.background_executor().spawn(async move {
            let root = selected_repo_path(&repo.core, &repo.workspace, &repo.repo)?;
            partial::preview(&repo.core.open_repo(&root)?, &path, staged)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |panel, cx| {
                panel.loading = false;
                match result {
                    Ok(preview) => panel.preview = Some(preview),
                    Err(error) => {
                        panel.preview = None;
                        panel.error = Some(locale::app_error(&error));
                    }
                }
                panel.finish_if_ready(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn finish_if_ready(&mut self, cx: &App) {
        if self.applying
            && !self.loading
            && self
                .owner
                .upgrade()
                .is_none_or(|owner| owner.read(cx).partial_refresh_complete())
        {
            self.applying = false;
        }
    }

    fn disabled(&self, cx: &App) -> bool {
        self.loading
            || self.applying
            || self.closing
            || self.error.is_some()
            || self
                .owner
                .upgrade()
                .is_none_or(|owner| !owner.read(cx).can_start_index_write())
    }

    fn has_preview(&self, token: &str) -> bool {
        self.preview
            .as_ref()
            .is_some_and(|preview| preview.token == token)
    }

    fn choose(
        &mut self,
        token: &SharedString,
        hunk: usize,
        line: usize,
        checked: bool,
        cx: &mut Context<Self>,
    ) {
        if self.disabled(cx) || !self.has_preview(token) {
            return;
        }
        if self
            .marked
            .as_ref()
            .is_none_or(|marked| marked.hunk != hunk || &marked.token != token)
        {
            self.marked = Some(Marked {
                token: token.clone(),
                hunk,
                lines: BTreeSet::new(),
            });
        }
        if let Some(marked) = &mut self.marked {
            if checked {
                marked.lines.insert(line);
            } else {
                marked.lines.remove(&line);
            }
        }
        cx.notify();
    }

    fn apply(&mut self, token: &str, hunk: usize, lines: Vec<usize>, cx: &mut Context<Self>) {
        if self.disabled(cx) || lines.is_empty() || !self.has_preview(token) {
            return;
        }
        if !self
            .owner
            .update(cx, |repo, cx| {
                repo.begin_partial_write(&self.path, self.staged, cx)
            })
            .unwrap_or(false)
        {
            return;
        }
        self.applying = true;
        let selection = Selection {
            token: token.to_owned(),
            hunk,
            lines,
        };
        let repo = self.repo.clone();
        let path = self.path.clone();
        let staged = self.staged;
        let owner = self.owner.clone();
        let task = cx.background_executor().spawn(async move {
            let root = selected_repo_path(&repo.core, &repo.workspace, &repo.repo)?;
            partial::apply(&repo.core.open_repo(&root)?, &path, staged, selection)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = owner.update(cx, |repo, cx| repo.finish_partial_write(cx));
            _ = this.update(cx, |panel, cx| match result {
                Ok(()) => panel.load(cx),
                Err(error) => {
                    panel.error = Some(locale::app_error(&error));
                    panel.finish_if_ready(cx);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
}

fn change_line(index: usize, text: &str) -> bool {
    index > 0 && (text.starts_with('+') || text.starts_with('-'))
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let disabled = self.disabled(cx);
        let mut body = div()
            .flex()
            .flex_col()
            .py(px(4.))
            .gap_2()
            .child(
                div()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(rgb(crate::palette::text_muted()))
                    .child(self.path.clone()),
            )
            .when(self.loading, |d| {
                d.child(
                    div()
                        .id("partial-loading")
                        .role(Role::Status)
                        .child(locale::label("Loading…", "正在加载…")),
                )
            })
            .when_some(self.error.clone(), |d, message| {
                d.child(
                    div()
                        .id("partial-error")
                        .role(Role::Alert)
                        .flex()
                        .flex_col()
                        .items_start()
                        .child(
                            div()
                                .w_full()
                                .text_size(px(14.))
                                .line_height(px(20.))
                                .text_color(rgb(crate::palette::text_muted()))
                                .child(message),
                        )
                        .child(
                            ui::button(
                                cx,
                                locale::label("Retry", "重试"),
                                !self.applying && !self.loading,
                                cx.listener(|panel, _, _, cx| panel.load(cx)),
                            )
                            .h(px(32.))
                            .px_3()
                            .text_size(px(14.)),
                        ),
                )
            });
        if let Some(preview) = &self.preview {
            let token = SharedString::from(preview.token.clone());
            body = body.child(
                div()
                    .id("partial-hunks")
                    .max_h(window.viewport_size().height * 0.55)
                    .overflow_scroll()
                    .children(preview.hunks.iter().enumerate().map(|(hunk, lines)| {
                        let whole: Vec<_> = lines
                            .iter()
                            .enumerate()
                            .filter(|(i, text)| change_line(*i, text))
                            .map(|(i, _)| i)
                            .collect();
                        let marked = self
                            .marked
                            .as_ref()
                            .filter(|marked| marked.hunk == hunk && marked.token == token)
                            .map(|marked| &marked.lines);
                        let selected: Vec<_> = marked.into_iter().flatten().copied().collect();
                        let count = locale::changes("partial", "lines")
                            .replace("{{count}}", &selected.len().to_string());
                        let whole_token = token.clone();
                        let selected_token = token.clone();
                        div()
                            .id(("partial-hunk", hunk))
                            .mb_2()
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(ui::button(
                                        cx,
                                        locale::changes("partial", "hunk"),
                                        !disabled && !whole.is_empty(),
                                        cx.listener(move |panel, _, _, cx| {
                                            panel.apply(&whole_token, hunk, whole.clone(), cx)
                                        }),
                                    ))
                                    .child(ui::button(
                                        cx,
                                        count,
                                        !disabled && !selected.is_empty(),
                                        cx.listener(move |panel, _, _, cx| {
                                            panel.apply(&selected_token, hunk, selected.clone(), cx)
                                        }),
                                    )),
                            )
                            .children(lines.iter().enumerate().map(|(line, raw)| {
                                let label = raw.trim_end_matches('\n').to_owned();
                                let checked = marked.is_some_and(|set| set.contains(&line));
                                div()
                                    .id(("patch-line", line))
                                    .flex()
                                    .items_center()
                                    .whitespace_nowrap()
                                    .font(crate::fonts::mono())
                                    .text_size(px(crate::fonts::mono_px(12.)))
                                    .line_height(px(crate::fonts::mono_px(16.)))
                                    .text_color(rgb(crate::palette::text_muted()))
                                    .h(px(crate::fonts::mono_px(16.)))
                                    .when(change_line(line, raw), |row| {
                                        let check_token = token.clone();
                                        let label_token = token.clone();
                                        let changed = cx.listener(
                                            move |panel, state: &CheckboxState, _, cx| {
                                                cx.stop_propagation();
                                                panel.choose(
                                                    &check_token,
                                                    hunk,
                                                    line,
                                                    matches!(state, CheckboxState::Checked),
                                                    cx,
                                                );
                                            },
                                        );
                                        row.child(
                                            Checkbox::new("apply-line")
                                                .checked(checked)
                                                .disabled(disabled)
                                                .accessibility_label(label.clone())
                                                .size(px(12.))
                                                .rounded(px(4.))
                                                .bg(if checked {
                                                    rgb(crate::palette::accent())
                                                } else {
                                                    rgb(crate::palette::panel())
                                                })
                                                .border_1()
                                                .border_color(rgb(crate::palette::border_default()))
                                                .when(checked, |d| {
                                                    d.child(crate::history::icon("check", 10.))
                                                })
                                                .on_change(move |state, _, window, cx| {
                                                    changed(&state, window, cx)
                                                }),
                                        )
                                        .on_click(
                                            cx.listener(move |panel, _, _, cx| {
                                                panel.choose(
                                                    &label_token,
                                                    hunk,
                                                    line,
                                                    !checked,
                                                    cx,
                                                );
                                            }),
                                        )
                                    })
                                    .child(div().child(format!(" {label}")))
                            }))
                    })),
            );
        }
        body
    }
}
