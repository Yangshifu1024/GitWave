//! One-time credential recovery for an HTTP Git operation.
use crate::{locale::auth_prompt as text, ui};
use gitwave_core::{
    domain::{
        error::AppError,
        error_codes::git::{CLONE_AUTH_FAILED, FETCH_AUTH_FAILED, PUSH_AUTH_FAILED},
    },
    infrastructure::git::credentials::InlineAuth,
};
use gpui_kit::{
    component::{
        WindowExt,
        dialog::DialogButtonProps,
        input::{Input, InputContentType, InputEvent, InputState},
    },
    prelude::*,
    *,
};

type ResultHandler = Box<dyn FnOnce(Option<InlineAuth>, &mut Window, &mut App)>;

pub(crate) fn challenge(error: &AppError) -> Option<(String, String)> {
    let AppError::Credential {
        code: CLONE_AUTH_FAILED | FETCH_AUTH_FAILED | PUSH_AUTH_FAILED,
        params,
        ..
    } = error
    else {
        return None;
    };
    let param = |name| {
        params
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.clone())
    };
    Some((param("remote")?, param("credential_origin")?))
}

/// A user-started attempt with no credentials yet may open the prompt once.
/// A retry already carrying credentials, and a background refresh, must not.
pub(crate) fn allow_prompt(supplied_auth: bool, background_refresh: bool) -> bool {
    !supplied_auth && !background_refresh
}

pub(crate) fn credentials_accepted(username: &str, token: &str) -> bool {
    !username.trim().is_empty() && !token.is_empty()
}

pub(crate) struct Prompt(Entity<Form>);

impl Prompt {
    pub(crate) fn cancel(self, window: &mut Window, cx: &mut App) {
        self.0
            .update(cx, |form, cx| form.finish(None, true, window, cx));
    }

    /// Ask the open dialog to close on its next frame. Used when the checkout
    /// that opened the prompt is no longer on screen and this call has no window.
    pub(crate) fn abandon(&self, cx: &mut App) {
        self.0.update(cx, |form, cx| {
            if form.on_result.is_none() || form.abandoned {
                return;
            }
            form.abandoned = true;
            cx.notify();
        });
    }
}

pub(crate) fn open(
    remote: &str,
    window: &mut Window,
    cx: &mut App,
    on_result: impl FnOnce(Option<InlineAuth>, &mut Window, &mut App) + 'static,
) -> Prompt {
    let description = text("description").replace("{{remote}}", remote);
    let close = cx.focus_handle();
    let cancel = cx.focus_handle();
    let save = cx.focus_handle();
    let form = cx.new(|cx| {
        let username = cx.new(|cx| InputState::new(window, cx).placeholder(text("username")));
        let token = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(text("token"))
                .masked(true)
        });
        for input in [&username, &token] {
            cx.subscribe(input, |_: &mut Form, _, event: &InputEvent, cx| {
                if matches!(
                    event,
                    InputEvent::Change | InputEvent::Focus | InputEvent::Blur
                ) {
                    cx.notify();
                }
            })
            .detach();
        }
        Form {
            username,
            token,
            remember: true,
            description,
            cancel: cancel.clone(),
            save: save.clone(),
            on_result: Some(Box::new(on_result)),
            abandoned: false,
            closing: false,
        }
    });
    let initial = form.read(cx).username.read(cx).focus_handle(cx);
    let prompt = Prompt(form.clone());
    let title = text("title");
    crate::ui::open_dialog(window, cx, move |dialog, window, cx| {
        let submit = form.clone();
        let dismissed = form.clone();
        let (close_focus, cancel_focus, save_focus) = (close.clone(), cancel.clone(), save.clone());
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
                            .id("fetch-auth-title")
                            .role(Role::Heading)
                            .aria_level(2)
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(15.5))
                            .line_height(px(24.))
                            .child(title),
                    )
                    .child(ui::dialog_close(cx, &close)),
            )
            .button_props(DialogButtonProps::default().on_ok(move |_, window, cx| {
                if save_focus.is_focused(window) {
                    submit.update(cx, |form, cx| form.submit(window, cx));
                    false
                } else {
                    close_focus.is_focused(window) || cancel_focus.is_focused(window)
                }
            }))
            .on_close(move |_, window, cx| {
                dismissed.update(cx, |form, cx| form.finish(None, false, window, cx));
            })
            .child(form.clone())
    });
    initial.focus(window, cx);
    prompt
}

struct Form {
    username: Entity<InputState>,
    token: Entity<InputState>,
    remember: bool,
    description: String,
    cancel: FocusHandle,
    save: FocusHandle,
    on_result: Option<ResultHandler>,
    abandoned: bool,
    closing: bool,
}

impl Form {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let username = self.username.read(cx).value();
        let token = self.token.read(cx).value();
        if !credentials_accepted(&username, &token) {
            return;
        }
        let username = username.trim().to_owned();
        let auth = InlineAuth::new(username, token.to_string(), self.remember);
        self.finish(Some(auth), true, window, cx);
    }

    fn finish(
        &mut self,
        auth: Option<InlineAuth>,
        close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(on_result) = self.on_result.take() {
            self.token
                .update(cx, |token, cx| token.set_value("", window, cx));
            if close {
                window.close_dialog(cx);
            }
            on_result(auth, window, cx);
        }
    }
}

impl Render for Form {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.abandoned && !self.closing {
            self.closing = true;
            cx.defer_in(window, |form, window, cx| {
                form.finish(None, true, window, cx);
            });
        }
        let valid = credentials_accepted(
            &self.username.read(cx).value(),
            &self.token.read(cx).value(),
        );
        let field = |input: &Entity<InputState>, label: &'static str, role: InputContentType| {
            let focused = input.read(cx).focus_handle(cx).is_focused(window);
            Input::new(input)
                .aria_label(label)
                .content_type(role)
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
                .text_size(px(14.))
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(rgb(0x535359))
                    .child(self.description.clone()),
            )
            .child(
                div()
                    .rounded(px(12.))
                    .bg(rgb(crate::palette::canvas()))
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(field(
                        &self.username,
                        text("username"),
                        InputContentType::Username,
                    ))
                    .child(field(
                        &self.token,
                        text("token"),
                        InputContentType::Password,
                    ))
                    .child(ui::checkbox(
                        cx,
                        "fetch-auth-remember",
                        text("remember"),
                        self.remember,
                        cx.listener(|form, checked: &bool, _, cx| {
                            form.remember = *checked;
                            cx.notify();
                        }),
                    )),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .mt_3()
                    .child(
                        ui::button(
                            cx,
                            text("cancel"),
                            true,
                            cx.listener(|form, _, window, cx| form.finish(None, true, window, cx)),
                        )
                        .track_focus(&self.cancel)
                        .w(relative(0.31))
                        .flex_none(),
                    )
                    .child(
                        ui::primary(
                            cx,
                            ui::button(
                                cx,
                                text("submit"),
                                valid,
                                cx.listener(|form, _, window, cx| form.submit(window, cx)),
                            ),
                        )
                        .track_focus(&self.save)
                        .flex_1()
                        .when(!valid, |button| {
                            button
                                .opacity(1.)
                                .bg(rgb(crate::palette::accent_disabled()))
                        }),
                    ),
            )
    }
}

#[cfg(test)]
#[path = "fetch_auth_tests.rs"]
mod tests;
