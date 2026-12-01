//! Workbench action bar's Save stash dialog.
use crate::{locale, repository::RepoView, ui};
use gpui_kit::{
    component::{
        WindowExt,
        dialog::DialogButtonProps,
        input::{Input, InputEvent, InputState},
    },
    prelude::*,
    *,
};

pub struct Draft {
    message: SharedString,
    include_untracked: bool,
    form: Option<WeakEntity<Form>>,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            message: "".into(),
            include_untracked: true,
            form: None,
        }
    }
}

fn text(key: &str) -> &'static str {
    locale::changes("stash", key)
}

pub fn open(target: WeakEntity<RepoView>, draft: Entity<Draft>, window: &mut Window, cx: &mut App) {
    let close = cx.focus_handle();
    let cancel = cx.focus_handle();
    let save = cx.focus_handle();
    let message = draft.read(cx).message.clone();
    let form = cx.new(|cx| {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(text("messagePlaceholder"))
                .default_value(message)
        });
        cx.subscribe_in(
            &input,
            window,
            |form: &mut Form, input, event, window, cx| match event {
                InputEvent::Change => {
                    let message = input.read(cx).value();
                    form.draft.update(cx, |draft, _| draft.message = message);
                }
                InputEvent::PressEnter { .. } => form.submit(window, cx),
                InputEvent::Focus | InputEvent::Blur => cx.notify(),
            },
        )
        .detach();
        Form {
            input,
            target,
            draft: draft.clone(),
            body: cx.focus_handle(),
            close: close.clone(),
            cancel: cancel.clone(),
            save: save.clone(),
            open: true,
            saving: false,
        }
    });
    draft.update(cx, |draft, _| draft.form = Some(form.downgrade()));
    let initial = form.read(cx).input.read(cx).focus_handle(cx);
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        let submit = form.clone();
        let dismissed = form.clone();
        let (cancel, save, close) = (cancel.clone(), save.clone(), close.clone());
        dialog
            .centered()
            .width((window.viewport_size().width * 0.9).min(px(480.)))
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
                            .id("save-stash-title")
                            .role(Role::Heading)
                            .aria_level(2)
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(15.5))
                            .line_height(px(24.))
                            .child(text("saveTitle")),
                    )
                    .child(ui::dialog_close(cx, &close)),
            )
            .button_props(DialogButtonProps::default().on_ok(move |_, window, cx| {
                if save.is_focused(window) {
                    submit.update(cx, |form, cx| form.submit(window, cx));
                    false
                } else {
                    cancel.is_focused(window) || close.is_focused(window)
                }
            }))
            .on_close(move |_, _, cx| {
                dismissed.update(cx, |form, _| form.open = false);
            })
            .child(form.clone())
    });
    initial.focus(window, cx);
}

struct Form {
    input: Entity<InputState>,
    target: WeakEntity<RepoView>,
    draft: Entity<Draft>,
    body: FocusHandle,
    close: FocusHandle,
    cancel: FocusHandle,
    save: FocusHandle,
    open: bool,
    saving: bool,
}

impl Form {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving || !self.open {
            return;
        }
        let message = self.input.read(cx).value();
        let message = message.trim_matches(locale::web_whitespace);
        let message = (!message.is_empty()).then(|| message.to_owned());
        let include_untracked = self.draft.read(cx).include_untracked;
        let Some(task) = self
            .target
            .update(cx, |repo, cx| {
                repo.start_stash(message, include_untracked, cx)
            })
            .ok()
            .flatten()
        else {
            return;
        };
        self.saving = true;
        cx.notify();
        let target = self.target.clone();
        let draft = self.draft.clone();
        cx.spawn_in(window, async move |form, cx| {
            let result = task.await;
            let saved = result.is_ok();
            let active = target
                .update(cx, |repo, cx| repo.finish_stash(saved, cx))
                .unwrap_or(false);
            if saved {
                let current = draft.update(cx, |draft, _| draft.form.clone());
                let clear = current
                    .and_then(|current| {
                        current
                            .update_in(cx, |state, window, cx| {
                                if !state.open {
                                    return true;
                                }
                                if state.target != target
                                    || !(state.body.contains_focused(window, cx)
                                        || state.close.is_focused(window))
                                {
                                    return false;
                                }
                                state.open = false;
                                window.close_dialog(cx);
                                true
                            })
                            .ok()
                    })
                    .unwrap_or(true);
                if clear {
                    draft.update(cx, |draft, _| draft.message = "".into());
                }
                return;
            }
            let message = locale::app_error(&result.expect_err("unsuccessful stash"));
            let handled = form
                .update_in(cx, |state, window, cx| {
                    if !state.open {
                        return false;
                    }
                    state.saving = false;
                    ui::show_error(message.clone(), window, cx);
                    cx.notify();
                    true
                })
                .unwrap_or(false);
            if !handled {
                _ = cx.update(|window, cx| {
                    if active && !window.has_active_dialog(cx) {
                        ui::show_error(message, window, cx);
                    } else {
                        crate::status::notice(message, false, cx);
                    }
                });
            }
        })
        .detach();
    }
}

impl Render for Form {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let can_save = !self.saving
            && self
                .target
                .upgrade()
                .is_some_and(|repo| repo.read(cx).can_save_stash(cx));
        let focused = self.input.read(cx).focus_handle(cx).is_focused(window);
        let input = Input::new(&self.input)
            .aria_label(text("messagePlaceholder"))
            .focus_bordered(false)
            .h(px(34.))
            .px(px(12.))
            .rounded(px(6.))
            .border_color(rgb(if focused {
                crate::palette::accent()
            } else {
                crate::palette::border_default()
            }))
            .when(focused, |input| {
                input.shadow(vec![
                    BoxShadow::new(px(0.), px(0.), rgb(crate::palette::accent()).into())
                        .spread_radius(px(1.)),
                ])
            })
            .bg(rgb(crate::palette::elevated()))
            .text_size(px(14.));
        let checkbox = ui::checkbox_control(
            cx,
            "stash-stage-new",
            text("stageNewFiles"),
            self.draft.read(cx).include_untracked,
            cx.listener(|form, checked: &bool, _, cx| {
                form.draft
                    .update(cx, |draft, _| draft.include_untracked = *checked);
                cx.notify();
            }),
        )
        .disabled(self.saving)
        .items_start()
        .w_full()
        .h_auto()
        .child(
            div()
                .flex()
                .flex_col()
                .line_height(px(18.))
                .child(text("stageNewFiles"))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(crate::palette::text_muted()))
                        .child(text("stageNewFilesHint")),
                ),
        );
        div()
            .track_focus(&self.body)
            .flex()
            .flex_col()
            .gap_3()
            .pt(px(3.))
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(rgb(crate::palette::text_secondary()))
                    .child(text("saveDescription")),
            )
            .child(
                div()
                    .rounded(px(12.))
                    .bg(rgb(crate::palette::canvas()))
                    .p_3()
                    .child(input),
            )
            .child(
                div()
                    .rounded(px(12.))
                    .bg(rgb(crate::palette::canvas()))
                    .p_3()
                    .child(checkbox),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .mt(px(9.))
                    .child(
                        ui::button(
                            cx,
                            locale::changes("action", "cancel"),
                            true,
                            cx.listener(|form, _, window, cx| {
                                form.open = false;
                                window.close_dialog(cx);
                            }),
                        )
                        .track_focus(&self.cancel)
                        .w(relative(0.29))
                        .flex_none(),
                    )
                    .child(
                        ui::primary(
                            cx,
                            ui::button(
                                cx,
                                text("saveButton"),
                                can_save,
                                cx.listener(|form, _, window, cx| form.submit(window, cx)),
                            ),
                        )
                        .track_focus(&self.save)
                        .flex_1(),
                    ),
            )
    }
}
