//! Tag editor and nested confirmation for a commit chosen in the workbench.
use std::collections::HashMap;

use crate::{history::Repository, locale, repository::RepoView, status, ui};
use gitwave_core::application::tag_management::{TagPlan, create_prepared, delete_prepared};
use gitwave_core::infrastructure::git::tag::TagInfo;
use gpui_kit::{
    base::Button,
    component::{
        WindowExt,
        dialog::{Dialog, DialogButtonProps},
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        tooltip::Tooltip,
    },
    prelude::*,
    *,
};

const ANNOTATION_CONTEXT: &str = "GitWaveTagAnnotation";

pub(crate) fn init(cx: &mut App) {
    let input = Some("GitWaveTagAnnotation > Input");
    cx.bind_keys([
        KeyBinding::new("tab", Unbind("input::IndentInline".into()), input),
        KeyBinding::new("shift-tab", Unbind("input::OutdentInline".into()), input),
    ]);
}

fn tag(key: &str) -> &'static str {
    locale::commit_message("tag", key)
}

fn action(key: &str) -> &'static str {
    locale::commit_message("action", key)
}

enum Write {
    Create { name: String, annotation: String },
    Delete(String),
}

struct HistoryDelete {
    owner: WeakEntity<RepoView>,
    target: Repository,
    plan: Option<TagPlan>,
    name: String,
    open: bool,
}

impl HistoryDelete {
    fn can_confirm(&self, cx: &App) -> bool {
        self.open
            && self.plan.is_some()
            && self.owner.upgrade().is_some_and(|owner| {
                let owner = owner.read(cx);
                owner.shows_history() && owner.can_save_stash(cx)
            })
    }

    fn close(&mut self) {
        self.open = false;
        self.plan = None;
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_confirm(cx)
            || !self
                .owner
                .update(cx, |owner, cx| owner.begin_branch_metadata(cx))
                .unwrap_or(false)
        {
            return;
        }
        let mut plan = self.plan.take().expect("prepared tag deletion");
        let core = self.target.core.clone();
        let owner = self.owner.clone();
        let name = self.name.clone();
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            let result = delete_prepared(&core, &mut plan, &name);
            (result, plan, name)
        });
        cx.spawn_in(window, async move |form, cx| {
            let (result, plan, name) = task.await;
            let active = owner
                .update(cx, |owner, cx| {
                    owner.finish_branch_metadata(result.is_ok(), cx);
                    owner.is_active()
                })
                .unwrap_or(false);
            _ = form.update_in(cx, |form, window, cx| {
                if form.open {
                    if result.is_ok()
                        || result.as_ref().is_err_and(|error| {
                            error.code() == gitwave_core::domain::error_codes::git::TAG_CHANGED
                        })
                    {
                        form.close();
                        window.close_dialog(cx);
                    } else {
                        form.plan = Some(plan);
                    }
                    cx.notify();
                }
            });
            if active {
                let message = match &result {
                    Ok(()) => locale::interpolate(locale::tag_delete("deleted"), |key| {
                        (key == "name").then_some(name.as_str())
                    }),
                    Err(error) => locale::app_error(error),
                };
                _ = cx.update(|_, cx| status::notice(message, result.is_ok(), cx));
            }
        })
        .detach();
    }
}

pub(crate) fn open_history_delete(
    owner: Entity<RepoView>,
    target: Repository,
    plan: TagPlan,
    name: String,
    window: &mut Window,
    cx: &mut App,
) {
    let description = locale::interpolate(locale::tag_delete("description"), |key| {
        (key == "name").then_some(name.as_str())
    });
    let title_focus = cx.focus_handle();
    let initial = title_focus.clone();
    let cancel = cx.focus_handle();
    let close = cx.focus_handle();
    let confirm = cx.focus_handle();
    let form = cx.new(|cx| {
        cx.observe_in(
            &owner,
            window,
            |form: &mut HistoryDelete, owner, window, cx| {
                if form.open && !owner.read(cx).shows_history() {
                    form.close();
                    window.close_dialog(cx);
                }
                cx.notify();
            },
        )
        .detach();
        HistoryDelete {
            owner: owner.downgrade(),
            target,
            plan: Some(plan),
            name,
            open: true,
        }
    });
    window.open_dialog(cx, move |dialog, window, cx| {
        let enter = form.clone();
        let dismiss = form.clone();
        let cancel_form = form.clone();
        let confirm_form = form.clone();
        let (cancel, close, confirm) = (cancel.clone(), close.clone(), confirm.clone());
        let enabled = form.read(cx).can_confirm(cx);
        shell(dialog, window)
            .title(heading(
                "history-tag-delete-title",
                locale::tag_delete("title"),
                &title_focus,
                &close,
            ))
            .button_props(DialogButtonProps::default().on_ok({
                let (cancel, close, confirm) = (cancel.clone(), close.clone(), confirm.clone());
                move |_, window, cx| {
                    if confirm.is_focused(window) {
                        enter.update(cx, |form, cx| form.submit(window, cx));
                        false
                    } else {
                        cancel.is_focused(window) || close.is_focused(window)
                    }
                }
            }))
            .on_close(move |_, _, cx| dismiss.update(cx, |form, _| form.close()))
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(rgb(0x535359))
                    .child(description.clone()),
            )
            .footer(footer(
                ui::button(action("cancel"), true, move |_, window, cx| {
                    cancel_form.update(cx, |form, _| form.close());
                    window.close_dialog(cx);
                })
                .track_focus(&cancel),
                ui::danger(ui::button(
                    action("delete"),
                    enabled,
                    move |_, window, cx| {
                        confirm_form.update(cx, |form, cx| form.submit(window, cx));
                    },
                ))
                .track_focus(&confirm),
            ))
    });
    initial.focus(window, cx);
}

struct Manager {
    owner: WeakEntity<RepoView>,
    target: Repository,
    plan: Option<TagPlan>,
    rows: Vec<TagInfo>,
    delete_focus: HashMap<String, FocusHandle>,
    name: Entity<InputState>,
    annotation: Entity<TextareaState>,
    annotation_height: Pixels,
    annotation_resize: Option<(Pixels, Pixels)>,
    scroll: ScrollHandle,
    short_sha: String,
    open: bool,
    pending: Option<String>,
    header: FocusHandle,
    body: FocusHandle,
    close_x: FocusHandle,
    close: FocusHandle,
    create: FocusHandle,
    confirm_header: FocusHandle,
    confirm_body: FocusHandle,
    confirm_x: FocusHandle,
    cancel: FocusHandle,
    delete: FocusHandle,
}

pub(crate) fn open(
    owner: &Entity<RepoView>,
    target: Repository,
    plan: TagPlan,
    window: &mut Window,
    cx: &mut App,
) {
    let short_sha = plan.tip().to_string()[..7].to_owned();
    let title = tag("managerTitle").replace("{{sha}}", &short_sha);
    let form = cx.new(|cx| {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder(tag("namePlaceholder")));
        let annotation = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(2)
                .placeholder(tag("annotationPlaceholder"))
        });
        cx.subscribe_in(
            &name,
            window,
            |form: &mut Manager, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => form.create(window, cx),
                InputEvent::Change | InputEvent::Focus | InputEvent::Blur => cx.notify(),
            },
        )
        .detach();
        cx.subscribe_in(&annotation, window, |_: &mut Manager, _, event, _, cx| {
            if matches!(event, InputEvent::Focus | InputEvent::Blur) {
                cx.notify();
            }
        })
        .detach();
        cx.observe_in(owner, window, |form: &mut Manager, owner, window, cx| {
            if form.open && !owner.read(cx).is_active() {
                let outside = window.focused(cx).filter(|focus| {
                    [
                        &form.header,
                        &form.body,
                        &form.close,
                        &form.create,
                        &form.confirm_header,
                        &form.confirm_body,
                        &form.cancel,
                        &form.delete,
                    ]
                    .into_iter()
                    .all(|scope| *focus != *scope && !scope.contains_focused(window, cx))
                });
                form.close_manager(window, cx);
                if let Some(focus) = outside {
                    focus.focus(window, cx);
                }
            }
        })
        .detach();
        let rows = plan.tags().to_vec();
        let delete_focus = rows
            .iter()
            .map(|tag| (tag.name.clone(), cx.focus_handle()))
            .collect();
        Manager {
            owner: owner.downgrade(),
            target,
            plan: Some(plan),
            rows,
            delete_focus,
            name,
            annotation,
            annotation_height: px(50.),
            annotation_resize: None,
            scroll: ScrollHandle::new(),
            short_sha,
            open: true,
            pending: None,
            header: cx.focus_handle(),
            body: cx.focus_handle(),
            close_x: cx.focus_handle(),
            close: cx.focus_handle(),
            create: cx.focus_handle(),
            confirm_header: cx.focus_handle(),
            confirm_body: cx.focus_handle(),
            confirm_x: cx.focus_handle(),
            cancel: cx.focus_handle(),
            delete: cx.focus_handle(),
        }
    });
    let state = form.read(cx);
    let initial = state.name.read(cx).focus_handle(cx);
    state.scroll.scroll_to_item(1);
    window.open_dialog(cx, move |dialog, window, cx| {
        let state = form.read(cx);
        let dismiss = form.clone();
        let enter = form.clone();
        let close = form.clone();
        let create = form.clone();
        let ready = state.can_create(cx);
        shell(dialog, window)
            .title(heading(
                "tag-manager-title",
                &title,
                &state.header,
                &state.close_x,
            ))
            .button_props(DialogButtonProps::default().on_ok(move |_, window, cx| {
                enter.update(cx, |form, cx| {
                    if form.create.is_focused(window) {
                        form.create(window, cx);
                    } else if form.close.is_focused(window) || form.close_x.is_focused(window) {
                        form.close_manager(window, cx);
                    }
                    false
                })
            }))
            .on_close(move |_, _, cx| dismiss.update(cx, |form, _| form.open = false))
            .child(form.clone())
            .footer(
                footer(
                    ui::button(action("close"), true, move |_, window, cx| {
                        close.update(cx, |form, cx| form.close_manager(window, cx));
                    })
                    .track_focus(&state.close),
                    ui::primary(ui::button(
                        tag("createButton"),
                        ready,
                        move |_, window, cx| {
                            create.update(cx, |form, cx| form.create(window, cx));
                        },
                    ))
                    .when(!ready, |button| button.opacity(1.).bg(rgb(0x7cbdf6)))
                    .track_focus(&state.create),
                )
                .mt(px(7.)),
            )
    });
    initial.focus(window, cx);
}

impl Manager {
    fn close_manager(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        self.close_confirmation(window, cx);
        self.open = false;
        self.annotation_resize = None;
        window.close_dialog(cx);
    }

    fn close_confirmation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending.take().is_some() {
            window.close_dialog(cx);
            cx.notify();
        }
    }

    fn can_create(&self, cx: &App) -> bool {
        self.plan.is_some()
            && self.pending.is_none()
            && !self
                .name
                .read(cx)
                .value()
                .trim_matches(locale::web_whitespace)
                .is_empty()
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.can_create(cx) {
            let name = self
                .name
                .read(cx)
                .value()
                .trim_matches(locale::web_whitespace)
                .to_owned();
            let annotation = self
                .annotation
                .read(cx)
                .value()
                .trim_matches(locale::web_whitespace)
                .to_owned();
            self.write(Write::Create { name, annotation }, window, cx);
        }
    }

    fn confirm_delete(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.plan.is_none() || self.pending.is_some() || !self.open {
            return;
        }
        let description = locale::tag_delete("description").replace("{{name}}", &name);
        self.pending = Some(name);
        let form = cx.entity();
        window.open_dialog(cx, move |dialog, window, cx| {
            let state = form.read(cx);
            let enter = form.clone();
            let dismissed = form.clone();
            let cancel = form.clone();
            let delete = form.clone();
            shell(dialog, window)
                // Kit cascades stacked dialogs downward. The original confirmation
                // overlays the workbench center, like the manager beneath it.
                .relative()
                .top(px(-16.))
                .title(heading(
                    "tag-delete-title",
                    locale::tag_delete("title"),
                    &state.confirm_header,
                    &state.confirm_x,
                ))
                .button_props(DialogButtonProps::default().on_ok(move |_, window, cx| {
                    enter.update(cx, |form, cx| {
                        if form.delete.is_focused(window) {
                            form.delete(window, cx);
                        } else if form.cancel.is_focused(window)
                            || form.confirm_x.is_focused(window)
                        {
                            form.close_confirmation(window, cx);
                        }
                        false
                    })
                }))
                .on_close(move |_, _, cx| {
                    dismissed.update(cx, |form, cx| {
                        form.pending = None;
                        cx.notify();
                    });
                })
                .child(
                    div()
                        .track_focus(&state.confirm_body)
                        .flex()
                        .flex_col()
                        .pt(px(3.))
                        .child(
                            div()
                                .pr(px(40.))
                                .text_size(px(14.))
                                .line_height(px(20.))
                                .text_color(rgb(0x535359))
                                .child(description.clone()),
                        ),
                )
                .footer(
                    footer(
                        ui::button(action("cancel"), true, move |_, window, cx| {
                            cancel.update(cx, |form, cx| form.close_confirmation(window, cx));
                        })
                        .track_focus(&state.cancel),
                        ui::danger(ui::button(
                            action("delete"),
                            state.plan.is_some(),
                            move |_, window, cx| {
                                delete.update(cx, |form, cx| form.delete(window, cx));
                            },
                        ))
                        .track_focus(&state.delete),
                    )
                    .mt(px(19.)),
                )
        });
        self.confirm_header.focus(window, cx);
    }

    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(name) = self.pending.clone() {
            self.write(Write::Delete(name), window, cx);
        }
    }

    fn write(&mut self, write: Write, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        let Some(mut plan) = self.plan.take() else {
            return;
        };
        let started = self
            .owner
            .update(cx, |owner, cx| owner.begin_branch_metadata(cx))
            .unwrap_or(false);
        if !started {
            self.plan = Some(plan);
            return;
        }
        let target = self.target.clone();
        let owner = self.owner.clone();
        let short_sha = self.short_sha.clone();
        let task = cx.background_executor().spawn(async move {
            let result = match &write {
                Write::Create { name, annotation } => {
                    create_prepared(&target.core, &plan, name, Some(annotation)).map(|_| ())
                }
                Write::Delete(name) => delete_prepared(&target.core, &mut plan, name),
            };
            (write, plan, result)
        });
        cx.notify();
        cx.spawn_in(window, async move |form, cx| {
            let (write, plan, result) = task.await;
            let active = owner
                .update(cx, |owner, cx| {
                    owner.finish_branch_metadata(result.is_ok(), cx);
                    owner.is_active()
                })
                .unwrap_or(false);
            let notice = match &result {
                Ok(()) => match &write {
                    Write::Create { name, .. } => Some((
                        locale::interpolate(tag("created"), |key| match key {
                            "sha" => Some(short_sha.as_str()),
                            "name" => Some(name.as_str()),
                            _ => None,
                        }),
                        true,
                    )),
                    Write::Delete(_) => None,
                },
                Err(error) => Some((locale::app_error(error), false)),
            };
            _ = form.update_in(cx, |form, window, cx| {
                form.rows = plan.tags().to_vec();
                form.plan = Some(plan);
                if form.open && result.is_ok() {
                    match write {
                        Write::Create { .. } => form.close_manager(window, cx),
                        Write::Delete(name) => {
                            form.close_confirmation(window, cx);
                            if form
                                .delete_focus
                                .remove(&name)
                                .is_some_and(|focus| focus.is_focused(window))
                            {
                                form.name.read(cx).focus_handle(cx).focus(window, cx);
                            }
                        }
                    }
                }
                cx.notify();
            });
            if active && let Some((message, success)) = notice {
                _ = cx.update(|_, cx| status::notice(message, success, cx));
            }
        })
        .detach();
    }

    fn annotation_field(&self, window: &Window, cx: &Context<Self>) -> Div {
        let max = (window.viewport_size().height - px(164.)).max(px(50.));
        let height = self.annotation_height.min(max);
        let focused = self.annotation.read(cx).focus_handle(cx).is_focused(window);
        let manager = cx.weak_entity();
        let drag = canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                let motion = manager.clone();
                let released = manager.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.capture() {
                        _ = motion.update(cx, |manager, cx| {
                            if event.pressed_button != Some(MouseButton::Left) {
                                manager.annotation_resize = None;
                            } else if let Some((y, start)) = manager.annotation_resize {
                                manager.annotation_height =
                                    (start + event.position.y - y).clamp(px(38.), max);
                                cx.notify();
                            }
                        });
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.capture() && event.button == MouseButton::Left {
                        _ = released.update(cx, |manager, _| manager.annotation_resize = None);
                    }
                });
            },
        )
        .absolute()
        .inset_0();
        div()
            .key_context(ANNOTATION_CONTEXT)
            .relative()
            .child(drag)
            .child(
                Textarea::new(&self.annotation)
                    .aria_label(tag("annotationPlaceholder"))
                    .h(height)
                    .px_3()
                    .rounded(px(6.))
                    .border_color(field_border(focused))
                    .when(focused, |input| input.shadow(field_ring(1.)))
                    .bg(rgb(0xf4f4f5))
                    .text_size(px(12.))
                    .line_height(px(16.)),
            )
            .child(
                div()
                    .id("resize-tag-annotation")
                    .absolute()
                    .bottom(px(2.))
                    .right(px(2.))
                    .size(px(14.))
                    .cursor(CursorStyle::ResizeUpRightDownLeft)
                    .child(
                        div()
                            .opacity(0.65)
                            .child(crate::history::icon("resize-corner", 10.)),
                    )
                    .capture_any_mouse_down(cx.listener(
                        move |manager, event: &MouseDownEvent, window, cx| {
                            if event.button == MouseButton::Left {
                                manager.annotation_resize = Some((event.position.y, height));
                                window.prevent_default();
                                cx.stop_propagation();
                            }
                        },
                    )),
            )
    }
}

impl Render for Manager {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = self.plan.is_some();
        let tags = group()
            .gap(px(6.))
            .when(self.rows.is_empty(), |group| {
                group.child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .italic()
                        .text_color(rgb(0x85858b))
                        .child(tag("none")),
                )
            })
            .children(self.rows.iter().map(|info| {
                let name = info.name.clone();
                let announce = tag("deleteAria").replace("{{name}}", &info.name);
                let button = Button::new(SharedString::from(format!("tag-remove/{name}")))
                    .track_focus(&self.delete_focus[&name])
                    .accessibility_label(announce)
                    .disabled(!ready)
                    .cursor_pointer()
                    .size(px(28.))
                    .flex_none()
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|button| button.bg(rgb(0xdfdfdf)))
                    .focus_visible(|button| button.border_1().border_color(rgb(0x0485f7)))
                    .child(crate::history::icon("trash", 13.))
                    .on_click(cx.listener(move |form, _, window, cx| {
                        form.confirm_delete(name.clone(), window, cx);
                    }));
                div()
                    .flex()
                    .items_center()
                    .px_2()
                    .py(px(6.))
                    .gap_2()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(rgb(0xdbdbdd))
                    .child(crate::history::icon("tag", 13.))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(info.name.clone()),
                            )
                            .when_some(
                                info.annotation
                                    .as_ref()
                                    .filter(|text| !text.is_empty())
                                    .cloned(),
                                |label, annotation| {
                                    label.child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "tag-annotation/{}",
                                                info.name
                                            )))
                                            .flex_none()
                                            .text_color(rgb(0x85858b))
                                            .child(tag("annotated"))
                                            .tooltip(move |w, cx| {
                                                Tooltip::new(annotation.clone()).build(w, cx)
                                            }),
                                    )
                                },
                            ),
                    )
                    .child(button)
            }));
        let name_focused = self.name.read(cx).focus_handle(cx).is_focused(window);
        // The original modal leaves 40px on each end of the viewport.
        // Reserve the title, footer and panel padding outside the scroll area.
        let body_max = (window.viewport_size().height - px(197.)).max(px(50.));
        div()
            .id("tag-manager-body")
            .track_focus(&self.body)
            .track_scroll(&self.scroll)
            .max_h(body_max)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .pt(px(3.))
            .child(tags)
            .child(
                group()
                    .mt_3()
                    .gap(px(7.))
                    .pb(px(11.))
                    .child(
                        Input::new(&self.name)
                            .aria_label(tag("namePlaceholder"))
                            .focus_bordered(false)
                            .h(px(33.))
                            .px_3()
                            .rounded(px(6.))
                            .border_color(field_border(name_focused))
                            .when(name_focused, |input| input.shadow(field_ring(2.)))
                            .bg(rgb(0xf4f4f5))
                            .text_size(px(14.)),
                    )
                    .child(self.annotation_field(window, cx)),
            )
    }
}

fn shell(dialog: Dialog, window: &Window) -> Dialog {
    dialog
        .centered()
        .width((window.viewport_size().width * 0.9).min(px(480.)))
        .rounded(px(12.))
        .bg(rgb(0xf4f4f5))
        .border_color(rgb(0xdbdbdd))
        .close_button(false)
}

fn heading(id: &'static str, title: &str, focus: &FocusHandle, close: &FocusHandle) -> Div {
    div()
        .track_focus(focus)
        .relative()
        .min_h(px(24.))
        .child(
            div()
                .id(id)
                .role(Role::Heading)
                .aria_level(2)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(15.5))
                .line_height(px(24.))
                .pr(px(40.))
                .child(title.to_owned()),
        )
        .child(ui::dialog_close(close))
}

fn group() -> Div {
    div()
        .flex()
        .flex_col()
        .rounded(px(12.))
        .bg(rgb(0xececee))
        .p_3()
}

fn footer(close: Button, action: Button) -> Div {
    div()
        .flex()
        .gap_2()
        .child(close.w(relative(0.3125)).flex_none())
        .child(action.flex_1())
}

fn field_border(focused: bool) -> Rgba {
    rgb(if focused { 0x0485f7 } else { 0xdbdbdd })
}

fn field_ring(spread: f32) -> Vec<BoxShadow> {
    vec![BoxShadow::new(px(0.), px(0.), rgb(0x0485f7).into()).spread_radius(px(spread))]
}
