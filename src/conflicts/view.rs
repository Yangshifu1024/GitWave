//! Layout for the merge banners, resolver and draft confirmation.
use super::{DismissPanel, PANEL_CONTEXT, Panel, Snapshot, markup::Hunk, seed, text};
use crate::{fonts, history::icon, locale, ui};
use gpui_kit::{
    base::Button,
    component::{WindowExt, dialog::DialogButtonProps, input::Textarea},
    prelude::*,
    *,
};

const EDITOR_LINE_HEIGHT: f64 = 20.;
const EDITOR_TOP_PADDING: f64 = 8.;

fn danger(
    cx: &App,
    label: &'static str,
    enabled: bool,
    action: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    ui::button(cx, label, enabled, action)
        .bg(rgb(0xff3737))
        .border_color(transparent_black())
        .text_color(white())
        .hover(|button| button.bg(rgb(0xe62e2e)))
}

fn abort_button(
    enabled: bool,
    action: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    Button::new("abort-merge")
        .accessibility_label(text("abortMerge"))
        .disabled(!enabled)
        .h(px(28.))
        .px_2()
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded(px(6.))
        .font_weight(FontWeight::MEDIUM)
        .bg(rgb(0xff3737))
        .text_color(white())
        .hover(|button| button.bg(rgb(0xe62e2e)))
        .focus_visible(|button| {
            button
                .border_1()
                .border_color(rgb(crate::palette::accent()))
        })
        .when(!enabled, |button| button.opacity(0.45))
        .child(
            svg()
                .path("icons/circle-x.svg")
                .size(px(14.))
                .text_color(white()),
        )
        .child(text("abortMerge"))
        .on_click(action)
}

fn warning(size: f32) -> impl IntoElement {
    svg()
        .path("icons/triangle-alert.svg")
        .size(px(size))
        .text_color(rgb(0xf2a30a))
}

fn banner_message(state: &Snapshot) -> String {
    let key = match (state.merging(), state.files.is_empty()) {
        (true, true) => "banner.mergeResolved",
        (true, false) => "banner.mergeCount",
        (false, _) => "banner.indexCount",
    };
    text(key).replace("{{count}}", &state.files.len().to_string())
}

pub fn banner(entity: &Entity<Panel>, cx: &App) -> Option<AnyElement> {
    let panel = entity.read(cx);
    if !panel.snapshot.active() {
        return None;
    }
    let open = entity.clone();
    let abort = entity.clone();
    let focus = panel.banner_focus.clone();
    let trigger = focus.clone();
    Some(
        div()
            .id("merge-banner")
            .h(px(42.))
            .px_4()
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .border_b_1()
            .border_color(rgb(crate::palette::border()))
            .bg(rgb(crate::palette::secondary()))
            .child(warning(14.))
            .child(
                div()
                    .id("merge-status")
                    .role(Role::Status)
                    .mr_auto()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(0x535359))
                    .child(banner_message(&panel.snapshot)),
            )
            .child(
                ui::primary(
                    cx,
                    ui::button(
                        cx,
                        text("banner.resolve"),
                        !panel.busy && !panel.snapshot.files.is_empty(),
                        move |_, window, cx| {
                            open.update(cx, |p, cx| p.open(trigger.clone(), window, cx))
                        },
                    ),
                )
                .track_focus(&focus),
            )
            .when(panel.snapshot.merging(), |bar| {
                bar.child(abort_button(!panel.file_busy(), move |_, window, cx| {
                    abort.update(cx, |p, cx| p.abort(window, cx));
                }))
            })
            .into_any_element(),
    )
}

pub fn changes_banner(entity: &Entity<Panel>, cx: &App) -> Option<AnyElement> {
    let panel = entity.read(cx);
    let count = panel.snapshot.files.len();
    if count == 0 {
        return None;
    }
    let open = entity.clone();
    let focus = panel.changes_focus.clone();
    let trigger = focus.clone();
    Some(
        div()
            .id("changes-conflict-banner")
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .px_3()
            .py_1()
            .border_b_1()
            // Web `border-warning/30` and `bg-warning/5`. Light warning
            // stays #f5a524; the wash follows the surface behind the bar.
            .border_color(rgb(0xf5a524).opacity(0.3))
            .bg(rgb(0xf5a524).opacity(0.05))
            .child(locale::workbench("conflicts").replace("{{count}}", &count.to_string()))
            .child(
                ui::button(
                    cx,
                    locale::workbench("resolve"),
                    !panel.busy,
                    move |_, window, cx| {
                        open.update(cx, |p, cx| p.open(trigger.clone(), window, cx));
                    },
                )
                .track_focus(&focus),
            )
            .into_any_element(),
    )
}

pub(super) fn confirm_close(panel: Entity<Panel>, window: &mut Window, cx: &mut App) {
    let initial = cx.focus_handle();
    let heading = initial.clone();
    let x = cx.focus_handle();
    let keep = cx.focus_handle();
    let discard = cx.focus_handle();
    let title = text("discard.title");
    let confirmation = cx.new(|cx| {
        cx.observe_in(&panel, window, |closed: &mut bool, panel, window, cx| {
            if !*closed && !panel.read(cx).is_open() {
                *closed = true;
                window.close_dialog(cx);
            }
        })
        .detach();
        false
    });
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        let click = panel.clone();
        let keys = panel.clone();
        let on_close = confirmation.clone();
        let key_focus = (x.clone(), keep.clone(), discard.clone());
        let content = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(rgb(0x535359))
                    .child(text("discard.description")),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        ui::button(cx, text("discard.keepEditing"), true, |_, window, cx| {
                            window.close_dialog(cx)
                        })
                        .track_focus(&keep),
                    )
                    .child(
                        danger(cx, text("discard.confirm"), true, move |_, window, cx| {
                            window.close_dialog(cx);
                            click.update(cx, |panel, cx| {
                                if panel.is_open() {
                                    panel.close(window, cx);
                                }
                            });
                        })
                        .track_focus(&discard),
                    ),
            );
        ui::dialog_surface(cx, dialog, window, title, 0.9, 480., content)
            .close_button(false)
            .title(
                div()
                    .id("discard-conflict-draft")
                    .role(Role::Heading)
                    .track_focus(&heading)
                    .relative()
                    .h(px(24.))
                    .text_size(px(15.5))
                    .line_height(px(24.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(title)
                    .child(ui::dialog_close(cx, &x)),
            )
            .button_props(DialogButtonProps::default().on_ok(move |_, window, cx| {
                if key_focus.2.is_focused(window) {
                    window.close_dialog(cx);
                    keys.update(cx, |panel, cx| {
                        if panel.is_open() {
                            panel.close(window, cx);
                        }
                    });
                    false
                } else {
                    key_focus.0.is_focused(window) || key_focus.1.is_focused(window)
                }
            }))
            .on_close(move |_, _, cx| on_close.update(cx, |closed, _| *closed = true))
    });
    initial.focus(window, cx);
}

impl Panel {
    fn jump(&mut self, hunk: &Hunk, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.file_busy()
            || window.has_active_dialog(cx)
            || self.markup_task.is_some()
            || self.hunks.get(index) != Some(hunk)
        {
            return;
        }
        self.region = index;
        if let Some(input) = &self.input {
            input.update(cx, |input, cx| {
                input.focus(window, cx);
                input.set_selected_range(hunk.selection.clone(), cx);
                let top = hunk.line as f64 * fonts::mono_px(EDITOR_LINE_HEIGHT as f32) as f64
                    - EDITOR_TOP_PADDING;
                input.set_scroll_y_f64(-top.max(0.), cx);
            });
        }
        cx.notify();
    }

    fn editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let file = self
            .selected
            .as_ref()
            .and_then(|file| file.source.as_ref())
            .map(|source| &source.sides);
        let Some((sides, input)) = file.zip(self.input.as_ref()) else {
            let message = if self.loading {
                locale::label("Loading…", "正在加载…")
            } else if self.snapshot.merging() && self.snapshot.files.is_empty() {
                text("banner.mergeResolved")
            } else {
                text("selectFile")
            };
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(14.))
                .text_color(rgb(crate::palette::text_muted()))
                .child(message)
                .into_any_element();
        };
        let hunks = &self.hunks;
        let busy = self.file_busy();
        let current = self.region.min(hunks.len().saturating_sub(1));
        let previous = current
            .checked_sub(1)
            .and_then(|i| hunks.get(i).cloned().map(|hunk| (hunk, i)));
        let next = hunks
            .get(current + 1)
            .cloned()
            .map(|hunk| (hunk, current + 1));
        let count = hunks.len();
        let label = if count == 0 {
            text("noConflicts").to_owned()
        } else {
            text(if count == 1 {
                "conflictCount_one"
            } else {
                "conflictCount_other"
            })
            .replace("{{count}}", &count.to_string())
        };
        let step = |id: &'static str,
                    icon_name: &'static str,
                    label: &'static str,
                    target: Option<(Hunk, usize)>| {
            let disabled = target.is_none() || busy || self.markup_task.is_some();
            Button::new(id)
                .accessibility_label(label)
                .disabled(disabled)
                .size(px(24.))
                .rounded(px(4.))
                .when(disabled, |button| button.opacity(0.45))
                .child(icon(icon_name, 14.))
                .on_click(cx.listener(move |panel, _, window, cx| {
                    if let Some((hunk, index)) = &target {
                        panel.jump(hunk, *index, window, cx);
                    }
                }))
        };
        let toolbar = |height| {
            div()
                .h(px(height))
                .flex_none()
                .flex()
                .items_center()
                .px_3()
                .gap_2()
                .border_b_1()
                .border_color(rgb(crate::palette::border()))
        };
        div()
            .id("conflict-file-editor")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                toolbar(45.)
                    .child(
                        div()
                            .mr_auto()
                            .min_w_0()
                            .truncate()
                            .font(fonts::mono())
                            .text_color(rgb(0x535359))
                            .child(sides.path.clone()),
                    )
                    .child(step(
                        "conflict-previous",
                        "chevron-up",
                        text("prev"),
                        previous,
                    ))
                    .child(div().text_color(rgb(0x535359)).child(label))
                    .child(step("conflict-next", "chevron-down", text("next"), next)),
            )
            .child(
                toolbar(41.)
                    .child(
                        ui::button(
                            cx,
                            text("useOurs"),
                            !busy,
                            cx.listener(|view, _, w, cx| view.change_side(true, w, cx)),
                        )
                        .border_color(transparent_black()),
                    )
                    .child(
                        ui::button(
                            cx,
                            text("useTheirs"),
                            !busy,
                            cx.listener(|view, _, w, cx| view.change_side(false, w, cx)),
                        )
                        .border_color(transparent_black()),
                    )
                    .child(
                        ui::button(
                            cx,
                            locale::ai_preview("open"),
                            !busy,
                            cx.listener(|view, _, window, cx| view.preview_explanation(window, cx)),
                        )
                        .border_color(transparent_black()),
                    )
                    .child(
                        Button::new("explain-conflict")
                            .accessibility_label(text("explain"))
                            .disabled(busy)
                            .h(px(28.))
                            .px_2()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(transparent_black())
                            .font_weight(FontWeight::MEDIUM)
                            .hover(|button| button.bg(rgb(crate::palette::secondary())))
                            .focus_visible(|button| {
                                button.border_color(rgb(crate::palette::accent()))
                            })
                            .when(busy, |button| button.opacity(0.45))
                            .child(icon("sparkles", 14.))
                            .child(text("explain"))
                            .on_click(cx.listener(|view, _, window, cx| view.explain(window, cx))),
                    )
                    .child(ui::primary(
                        cx,
                        ui::button(
                            cx,
                            text("markResolved"),
                            !busy,
                            cx.listener(|view, _, window, cx| view.resolve(window, cx)),
                        ),
                    )),
            )
            .child(
                div()
                    .id("conflict-sides")
                    .flex_none()
                    .max_h(px(144.))
                    .flex()
                    .gap(px(1.))
                    .bg(rgb(crate::palette::border()))
                    .border_b_1()
                    .border_color(rgb(crate::palette::border()))
                    .children(
                        [
                            ("sides.ours", &sides.ours),
                            ("sides.base", &sides.base),
                            ("sides.theirs", &sides.theirs),
                        ]
                        .into_iter()
                        .map(|(label, value)| {
                            div()
                                .id(label)
                                .flex_1()
                                .min_w_0()
                                .overflow_y_scroll()
                                .bg(rgb(crate::palette::secondary()))
                                .p_2()
                                .child(
                                    div()
                                        .text_size(px(10.))
                                        .line_height(px(11.))
                                        .mb_1()
                                        .text_color(rgb(crate::palette::text_muted()))
                                        .child(text(label).to_uppercase()),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.))
                                        .line_height(px(14.))
                                        .font(fonts::mono())
                                        .text_color(rgb(0x535359))
                                        .child(value.as_deref().map_or_else(
                                            || text("sides.missing").to_owned(),
                                            |value| {
                                                value.strip_suffix('\n').unwrap_or(value).to_owned()
                                            },
                                        )),
                                )
                        }),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .bg(rgb(crate::palette::canvas()))
                            .child(
                                Textarea::new(input)
                                    .aria_label(text("editorAria"))
                                    .appearance(false)
                                    .bordered(false)
                                    .disabled(busy)
                                    .h(relative(1.))
                                    .w_full()
                                    .px(px(2.))
                                    .py(px(2.))
                                    .font(fonts::mono())
                                    .text_size(px(fonts::mono_px(12.)))
                                    .line_height(px(fonts::mono_px(EDITOR_LINE_HEIGHT as f32))),
                            ),
                    )
                    .when_some(
                        self.explanation.clone().filter(|text| !text.is_empty()),
                        |row, explanation| {
                            row.child(
                                div()
                                    .id("conflict-explanation")
                                    .w(px(320.))
                                    .flex_none()
                                    .overflow_y_scroll()
                                    .border_l_1()
                                    .border_color(rgb(crate::palette::border()))
                                    .bg(rgb(crate::palette::secondary()))
                                    .p_3()
                                    .child(
                                        div()
                                            .id("conflict-explanation-heading")
                                            .role(Role::Heading)
                                            .mb_2()
                                            .text_color(rgb(crate::palette::text_secondary()))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(text("explainHeading")),
                                    )
                                    .child(div().line_height(px(16.)).child(explanation)),
                            )
                        },
                    ),
            )
            .into_any_element()
    }
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = text(if self.snapshot.merging() {
            "title"
        } else {
            "indexTitle"
        })
        .replace("{{total}}", &self.snapshot.files.len().to_string());
        let title_row = div()
            .h(px(52.))
            .px_4()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(rgb(crate::palette::border()))
            .child(warning(16.))
            .child(
                div()
                    .id("conflicts-title")
                    .role(Role::Heading)
                    .mr_auto()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .when(self.snapshot.merging(), |row| {
                row.child(abort_button(
                    !self.file_busy(),
                    cx.listener(|panel, _, window, cx| panel.abort(window, cx)),
                ))
            })
            .child(
                Button::new("close-conflict-panel")
                    .accessibility_label(text("close"))
                    .size(px(24.))
                    .rounded(px(4.))
                    .hover(|d| d.bg(rgb(crate::palette::row_hover())))
                    .child(icon("x", 14.))
                    .on_click(cx.listener(|panel, _, window, cx| panel.request_close(window, cx))),
            );
        let selected = self.selected.as_ref().map(|file| file.path.as_str());
        let editor = self.editor(cx);
        let files = div()
            .id("conflicted-files")
            .role(Role::ListBox)
            .aria_label(text("fileListAria"))
            .w(px(256.))
            .flex_none()
            .min_h_0()
            .overflow_y_scroll()
            .border_r_1()
            .border_color(rgb(crate::palette::border()))
            .p_1()
            .children(self.resolved.iter().map(|path| {
                div()
                    .p_2()
                    .text_color(rgb(crate::palette::text_muted()))
                    .child(text("marked").replace("{{path}}", path))
            }))
            .when(self.snapshot.files.is_empty(), |list| {
                list.child(
                    div()
                        .p_3()
                        .text_color(rgb(crate::palette::text_muted()))
                        .child(text("emptyList")),
                )
            })
            .children(self.snapshot.files.iter().map(|path| {
                let target = path.clone();
                let name = path.rsplit('/').next().unwrap_or(path);
                let live_draft = self
                    .selected
                    .as_ref()
                    .filter(|file| file.path == *path)
                    .and_then(|file| file.source.as_ref())
                    .zip(self.input.as_ref());
                let dirty = live_draft.map_or_else(
                    || self.drafts.contains_key(path),
                    |(source, input)| input.read(cx).text() != seed(&source.sides),
                );
                let label = if dirty {
                    format!("{name} · {}", text("unsaved"))
                } else {
                    name.to_owned()
                };
                Button::new(SharedString::from(path.clone()))
                    .role(Role::ListBoxOption)
                    .accessibility_label(path.clone())
                    .disabled(self.file_busy())
                    .w_full()
                    .h(px(28.))
                    .px_3()
                    .flex()
                    .items_center()
                    .justify_start()
                    .rounded(px(6.))
                    .hover(|row| row.bg(rgb(crate::palette::row_hover())))
                    .when(Some(path.as_str()) == selected, |row| {
                        row.bg(rgb(crate::palette::history_selection()))
                    })
                    .child(div().truncate().child(label))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.select(target.clone(), window, cx)
                    }))
            }));
        div()
            .id("merge-conflict-panel")
            .key_context(PANEL_CONTEXT)
            .track_focus(&self.panel_focus)
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(rgb(crate::palette::panel()))
            .on_action(
                cx.listener(|view, _: &DismissPanel, window, cx| view.request_close(window, cx)),
            )
            .child(title_row)
            .when_some(self.error.clone(), |panel, message| {
                panel.child(
                    div()
                        .id("conflict-error")
                        .role(Role::Alert)
                        .p_3()
                        .text_color(rgb(0xc53e51))
                        .child(message),
                )
            })
            .child(div().flex_1().min_h_0().flex().child(files).child(editor))
    }
}
