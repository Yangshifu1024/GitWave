//! Edit a confirmed interactive rebase plan for one selected repository.
use std::sync::Arc;

use gitwave_core::{
    application::branch_checkout::rebase::InteractiveRebasePlan,
    domain::error_codes::git::IREBASE_TARGET_CHANGED,
    infrastructure::git::interactive_rebase::{InteractiveRebaseAction, InteractiveRebaseTodo},
};
use gpui_kit::{
    component::{
        IndexPath, WindowExt,
        dialog::DialogButtonProps,
        input::{Textarea, TextareaState},
        select::{SearchableVec, Select, SelectEvent, SelectState},
    },
    prelude::*,
    *,
};

use crate::{history::icon, locale, repository::RepoView, ui};

const ACTIONS: [(&str, InteractiveRebaseAction); 6] = {
    use InteractiveRebaseAction::*;
    [
        ("pick", Pick),
        ("reword", Reword),
        ("edit", Edit),
        ("squash", Squash),
        ("fixup", Fixup),
        ("drop", Drop),
    ]
};

fn text(key: &str) -> &'static str {
    locale::branches(&format!("irebase.{key}"))
}

fn message_placeholder(action: &InteractiveRebaseAction) -> Option<&'static str> {
    match action {
        InteractiveRebaseAction::Reword => Some(text("rewordPlaceholder")),
        InteractiveRebaseAction::Squash => Some(text("squashPlaceholder")),
        _ => None,
    }
}

struct Row {
    todo: InteractiveRebaseTodo,
    focus: FocusHandle,
    select: Entity<SelectState<SearchableVec<&'static str>>>,
    message: Entity<TextareaState>,
}

struct Form {
    plan: Arc<InteractiveRebasePlan>,
    owner: Entity<RepoView>,
    upstream: String,
    rows: Vec<Row>,
    cancel: FocusHandle,
    start: FocusHandle,
    open: bool,
    writing: bool,
    error: Option<String>,
}

struct DragRow {
    owner: EntityId,
    oid: String,
    summary: String,
}

struct DragPreview(String);

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .bg(rgb(crate::palette::secondary()))
            .text_size(px(12.))
            .child(self.0.clone())
    }
}

pub(crate) fn open(
    owner: Entity<RepoView>,
    upstream: String,
    plan: InteractiveRebasePlan,
    window: &mut Window,
    cx: &mut App,
) {
    let title = text("title").replace("{{name}}", &upstream);
    let heading = cx.focus_handle();
    let initial = heading.clone();
    let close = cx.focus_handle();
    let form = cx.new(|cx| {
        let rows = plan
            .todos()
            .iter()
            .cloned()
            .map(|todo| {
                let action = ACTIONS
                    .iter()
                    .position(|(_, action)| *action == todo.action);
                let select = cx.new(|cx| {
                    SelectState::new(
                        SearchableVec::new(
                            ACTIONS.iter().map(|(label, _)| *label).collect::<Vec<_>>(),
                        ),
                        action.map(IndexPath::new),
                        window,
                        cx,
                    )
                });
                let oid = todo.oid.clone();
                cx.subscribe_in(
                    &select,
                    window,
                    move |form: &mut Form, _, event, window, cx| {
                        if let SelectEvent::Confirm(Some(label)) = event
                            && let Some((_, action)) =
                                ACTIONS.iter().find(|(name, _)| name == label)
                            && let Some(row) = form.rows.iter_mut().find(|row| row.todo.oid == oid)
                        {
                            row.todo.action = *action;
                            if let Some(placeholder) = message_placeholder(action) {
                                row.message.update(cx, |message, cx| {
                                    message.set_placeholder(placeholder, window, cx)
                                });
                            }
                            cx.notify();
                        }
                    },
                )
                .detach();
                let message = cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .default_value(todo.message.clone().unwrap_or_default())
                });
                Row {
                    todo,
                    focus: cx.focus_handle(),
                    select,
                    message,
                }
            })
            .collect();
        cx.observe_in(&owner, window, |form: &mut Form, owner, window, cx| {
            if !owner.read(cx).is_active() && std::mem::replace(&mut form.open, false) {
                window.close_dialog(cx);
            } else {
                cx.notify();
            }
        })
        .detach();
        Form {
            plan: Arc::new(plan),
            owner,
            upstream,
            rows,
            cancel: cx.focus_handle(),
            start: cx.focus_handle(),
            open: true,
            writing: false,
            error: None,
        }
    });
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        let enter = form.clone();
        let cancel = form.clone();
        let dismiss = form.clone();
        let close_key = close.clone();
        dialog
            .centered()
            .width((window.viewport_size().width * 0.9).min(px(672.)))
            .bg(rgb(crate::palette::elevated()))
            .close_button(false)
            .title(
                div()
                    .id("interactive-rebase-heading")
                    .track_focus(&heading)
                    .relative()
                    .pr_8()
                    .child(
                        div()
                            .id("interactive-rebase-title")
                            .role(Role::Heading)
                            .aria_level(2)
                            .child(title.clone()),
                    )
                    .child(ui::dialog_close(cx, &close)),
            )
            .button_props(
                DialogButtonProps::default()
                    .on_ok(move |_, window, cx| {
                        enter.update(cx, |form, cx| {
                            if close_key.is_focused(window) || form.cancel.is_focused(window) {
                                form.dismiss(window, cx);
                            } else if form.start.is_focused(window) {
                                form.submit(window, cx);
                            }
                        });
                        false
                    })
                    .on_cancel(move |_, window, cx| {
                        cancel.update(cx, |form, cx| form.dismiss(window, cx));
                        false
                    }),
            )
            .on_close(move |_, _, cx| dismiss.update(cx, |form, _| form.open = false))
            .child(form.clone())
    });
    initial.focus(window, cx);
}

impl Form {
    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.writing && std::mem::replace(&mut self.open, false) {
            window.close_dialog(cx);
        }
    }

    fn reorder(&mut self, oid: &str, target: usize, cx: &mut Context<Self>) {
        if self.writing || target >= self.rows.len() {
            return;
        }
        if let Some(from) = self.rows.iter().position(|row| row.todo.oid == oid)
            && from != target
        {
            let row = self.rows.remove(from);
            self.rows.insert(target, row);
            cx.notify();
        }
    }

    fn can_submit(&self, cx: &App) -> bool {
        let owner = self.owner.read(cx);
        !self.writing
            && !self.rows.is_empty()
            && owner.can_save_stash(cx)
            && !owner.is_rebase_paused()
            && owner.working_copy_change_count() == 0
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open || !self.can_submit(cx) {
            return;
        }
        let todos = self
            .rows
            .iter()
            .map(|row| {
                let mut todo = row.todo.clone();
                todo.message = match &todo.action {
                    InteractiveRebaseAction::Reword | InteractiveRebaseAction::Squash => {
                        let message = row.message.read(cx).value();
                        (!message.is_empty()).then(|| message.to_string())
                    }
                    _ => None,
                };
                todo
            })
            .collect();
        let owner = self.owner.clone();
        let Some(task) = owner.update(cx, |owner, cx| {
            owner.start_interactive_rebase(self.plan.clone(), todos, cx)
        }) else {
            return;
        };
        self.writing = true;
        self.error = None;
        cx.notify();
        let upstream = self.upstream.clone();
        cx.spawn_in(window, async move |form, cx| {
            let result = task.await;
            _ = form.update_in(cx, |form, window, cx| {
                form.writing = false;
                match &result {
                    Ok(_) => form.dismiss(window, cx),
                    Err(error) if error.code() == IREBASE_TARGET_CHANGED => {
                        form.dismiss(window, cx)
                    }
                    Err(error) => form.error = Some(locale::app_error(error)),
                }
                cx.notify();
            });
            _ = cx.update(|_, cx| {
                owner.update(cx, |owner, cx| {
                    owner.finish_interactive_rebase(&result, &upstream, cx);
                })
            });
        })
        .detach();
    }
}

impl Render for Form {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut list = div()
            .id("interactive-rebase-todos")
            .flex()
            .flex_col()
            .gap_1()
            .p_1()
            .border_1()
            .border_color(rgb(crate::palette::border()))
            .rounded_md()
            .overflow_y_scroll()
            .max_h(window.viewport_size().height * 0.48);
        for (index, row) in self.rows.iter().enumerate() {
            let oid = row.todo.oid.clone();
            let focus = row.focus.clone();
            let summary_focus = focus.clone();
            let owner = cx.entity_id();
            let data = DragRow {
                owner,
                oid: oid.clone(),
                summary: row.todo.summary.clone(),
            };
            let action = Select::new(&row.select)
                .accessibility_label(text("actionAria"))
                .disabled(self.writing)
                .w(px(90.))
                .h(px(24.))
                .text_size(px(12.));
            let mut item = div()
                .id(SharedString::from(format!("interactive-rebase-todo-{oid}")))
                .role(Role::Group)
                .aria_label(row.todo.summary.clone())
                .aria_description(locale::conflicts("reorderHint"))
                .track_focus(&focus)
                .tab_stop(true)
                .flex()
                .flex_col()
                .gap_1()
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(if focus.is_focused(window) {
                    rgb(crate::palette::accent())
                } else {
                    rgb(crate::palette::secondary())
                })
                .bg(rgb(crate::palette::secondary()))
                .on_key_down(cx.listener(move |form, event: &KeyDownEvent, window, cx| {
                    if !focus.is_focused(window) || !event.keystroke.modifiers.alt {
                        return;
                    }
                    let target = match event.keystroke.key.as_str() {
                        "up" => index.checked_sub(1),
                        "down" => Some(index + 1),
                        _ => return,
                    };
                    if let Some(target) = target {
                        form.reorder(&oid, target, cx);
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                }));
            if !self.writing {
                item = item.on_drop(cx.listener(move |form, drag: &DragRow, _, cx| {
                    if drag.owner == owner {
                        form.reorder(&drag.oid, index, cx);
                    }
                }));
            }
            let mut grip = div()
                .id(SharedString::from(format!(
                    "interactive-rebase-drag-{}",
                    row.todo.oid
                )))
                .flex_none()
                .child(icon("grip-vertical", 14.));
            if !self.writing {
                grip = grip.cursor_grab().on_drag(data, |row, _, _, cx| {
                    cx.new(|_| DragPreview(row.summary.clone()))
                });
            }
            item = item.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(grip)
                    .child(div().w(px(90.)).flex_none().child(action))
                    .child(
                        div()
                            .text_size(px(11.))
                            .flex_none()
                            .text_color(rgb(crate::palette::text_muted()))
                            .child(row.todo.oid.chars().take(7).collect::<String>()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                summary_focus.focus(window, cx);
                            })
                            .child(row.todo.summary.clone()),
                    ),
            );
            if let Some(placeholder) = message_placeholder(&row.todo.action) {
                item = item.child(
                    Textarea::new(&row.message)
                        .aria_label(placeholder)
                        .disabled(self.writing)
                        .h(px(48.))
                        .text_size(px(12.)),
                );
            }
            list = list.child(item);
        }
        let dirty_count = self.owner.read(cx).working_copy_change_count();
        let body = if self.rows.is_empty() {
            div()
                .text_size(px(14.))
                .text_color(rgb(crate::palette::text_muted()))
                .child(text("upToDate").replace("{{name}}", &self.upstream))
                .into_any_element()
        } else {
            list.into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(crate::palette::text_muted()))
                    .child(text("hint")),
            )
            .when(dirty_count > 0, |dialog| {
                dialog.child(
                    div().text_color(rgb(0xc23d43)).child(
                        text(if dirty_count == 1 {
                            "dirtyWarning_one"
                        } else {
                            "dirtyWarning_other"
                        })
                        .replace("{{count}}", &dirty_count.to_string()),
                    ),
                )
            })
            .when_some(self.error.clone(), |dialog, error| {
                dialog.child(div().text_color(rgb(0xc23d43)).child(error))
            })
            .child(body)
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        ui::button(
                            cx,
                            locale::branches("cancel"),
                            !self.writing,
                            cx.listener(|form, _, window, cx| form.dismiss(window, cx)),
                        )
                        .track_focus(&self.cancel),
                    )
                    .child(
                        ui::primary(
                            cx,
                            ui::button(
                                cx,
                                text("start"),
                                self.can_submit(cx),
                                cx.listener(|form, _, window, cx| form.submit(window, cx)),
                            ),
                        )
                        .track_focus(&self.start),
                    ),
            )
    }
}
